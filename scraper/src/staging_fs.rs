//! Hardened staging filesystem isolation, path safety, no-clobber writes, and snapshot hashing.
//!
//! This module enforces strict boundaries between staging run directories and the catalog tree:
//! - Catalog identifiers and relative candidate paths are validated against traversal, ADS (`:`),
//!   control/whitespace characters, trailing dots/spaces, and Windows reserved device names.
//! - Existing path components are checked with `std::fs::symlink_metadata` to reject symlinks and,
//!   on Windows, NTFS reparse points / junctions (`FILE_ATTRIBUTE_REPARSE_POINT`).
//! - Candidate file writes use exclusive creation (`OpenOptions::create_new(true)`) and track
//!   case-insensitive relative paths to prevent collisions across case-insensitive filesystems.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

const MAX_IDENTIFIER_BYTES: usize = 128;
const MAX_FILENAME_BYTES: usize = 255;
const MAX_RUN_ID_BYTES: usize = 120;
const TEMP_CREATE_MAX_ATTEMPTS: usize = 16;

/// Filename for the ownership marker written atomically inside each isolated staging run dir.
pub const STAGING_OWNERSHIP_MARKER_FILENAME: &str = ".almanac-staging-run.json";
/// Current schema version for [`StagingOwnershipMarker`].
pub const STAGING_OWNERSHIP_MARKER_SCHEMA_VERSION: u8 = 1;
/// Owner identifier recorded in [`StagingOwnershipMarker`].
pub const STAGING_OWNERSHIP_OWNER: &str = "almanac-scraper";

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Ownership marker atomically written inside each newly created staging run directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagingOwnershipMarker {
    pub schema_version: u8,
    pub owner: String,
    pub run_id: String,
    pub run_dir_name: String,
}

/// Isolated staging workspace for a single scraper run, guaranteed to reside outside `catalog_root`.
#[derive(Debug, Clone)]
pub struct StagingRoot {
    root: PathBuf,
    catalog_root: PathBuf,
    seen_lower_paths: HashSet<String>,
}

/// SHA-256 digest and byte length of a single file inside the catalog tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogFileDigest {
    pub relative_path: String,
    pub sha256: String,
    pub byte_len: u64,
}

/// Deterministic SHA-256 snapshot digest across `providers/`, `models/`, and `aliases.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogSnapshotDigest {
    pub sha256: String,
    pub file_count: usize,
    pub files: Vec<CatalogFileDigest>,
}

impl StagingRoot {
    /// Returns the path to this isolated staging run directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the catalog root path this staging run is isolated from.
    pub fn catalog_root(&self) -> &Path {
        &self.catalog_root
    }

    /// Returns the set of lowercased relative paths already recorded in this staging run.
    pub fn seen_lower_paths(&self) -> &HashSet<String> {
        &self.seen_lower_paths
    }

    /// Creates a brand-new isolated per-run directory `<staging_parent_or_dir>/run-<safe_run_id>`.
    ///
    /// Fails if `staging_parent_or_dir` is equal to, inside, or an ancestor of `catalog_root`
    /// (verified using both lexical normalization and canonicalized existing ancestors), if any
    /// inspected path component is a symlink or Windows reparse point, or if the target run
    /// directory already exists.
    pub fn create_isolated(
        staging_parent_or_dir: &Path,
        catalog_root: &Path,
        run_id: &str,
    ) -> Result<Self> {
        let run_dir_name = validate_run_id_dir_name(run_id)?;
        ensure!(
            !staging_parent_or_dir.as_os_str().is_empty(),
            "staging directory path must not be empty"
        );
        ensure!(
            !catalog_root.as_os_str().is_empty(),
            "catalog root path must not be empty"
        );

        check_catalog_root_safe_if_exists(catalog_root)?;
        verify_isolated_from_catalog(staging_parent_or_dir, catalog_root)?;

        ensure_safe_parent_directory(staging_parent_or_dir)?;

        let run_dir = staging_parent_or_dir.join(&run_dir_name);
        verify_isolated_from_catalog(&run_dir, catalog_root)?;

        // Never reuse an existing run directory: `create_dir` fails atomically if it exists.
        std::fs::create_dir(&run_dir)
            .with_context(|| format!("creating isolated staging run dir {}", run_dir.display()))?;

        // Re-verify the created directory is a real non-symlink, non-reparse directory.
        let meta = std::fs::symlink_metadata(&run_dir)
            .with_context(|| format!("verifying staging run dir {}", run_dir.display()))?;
        reject_symlink_or_reparse_meta(&run_dir, &meta)?;
        ensure!(
            meta.file_type().is_dir(),
            "created staging run path {} is not a directory",
            run_dir.display()
        );

        let marker = StagingOwnershipMarker {
            schema_version: STAGING_OWNERSHIP_MARKER_SCHEMA_VERSION,
            owner: STAGING_OWNERSHIP_OWNER.to_string(),
            run_id: run_id.to_string(),
            run_dir_name,
        };
        let marker_bytes =
            serde_json::to_vec_pretty(&marker).context("serializing staging ownership marker")?;
        if let Err(err) =
            write_atomic_file(&run_dir, STAGING_OWNERSHIP_MARKER_FILENAME, &marker_bytes)
                .with_context(|| {
                    format!("writing staging ownership marker in {}", run_dir.display())
                })
        {
            let _ = std::fs::remove_dir(&run_dir);
            return Err(err);
        }

        let abs_root = to_absolute_lexical(&run_dir)?;
        let abs_catalog = to_absolute_lexical(catalog_root)?;
        let mut seen_lower_paths = HashSet::new();
        seen_lower_paths.insert(STAGING_OWNERSHIP_MARKER_FILENAME.to_ascii_lowercase());

        Ok(Self {
            root: abs_root,
            catalog_root: abs_catalog,
            seen_lower_paths,
        })
    }

    /// Opens an existing isolated staging run directory for inspection, validation, or
    /// reconciliation.
    ///
    /// Verifies that `run_dir` exists, is a real non-symlink/non-reparse directory, lies strictly
    /// outside `catalog_root`, and contains no symlinks or Windows reparse points.
    pub fn open_existing_run(run_dir: &Path, catalog_root: &Path) -> Result<Self> {
        ensure!(
            !run_dir.as_os_str().is_empty(),
            "staging run directory path must not be empty"
        );
        ensure!(
            !catalog_root.as_os_str().is_empty(),
            "catalog root path must not be empty"
        );

        check_catalog_root_safe_if_exists(catalog_root)?;

        let meta = std::fs::symlink_metadata(run_dir)
            .with_context(|| format!("inspecting staging run dir {}", run_dir.display()))?;
        reject_symlink_or_reparse_meta(run_dir, &meta)?;
        ensure!(
            meta.file_type().is_dir(),
            "staging run path {} is not a directory",
            run_dir.display()
        );

        verify_isolated_from_catalog(run_dir, catalog_root)?;

        let abs_root = to_absolute_lexical(run_dir)?;
        let abs_catalog = to_absolute_lexical(catalog_root)?;
        let mut seen_lower_paths = HashSet::new();

        for entry in WalkDir::new(&abs_root).follow_links(false) {
            let entry = entry.with_context(|| {
                format!("walking existing staging run dir {}", abs_root.display())
            })?;
            let entry_path = entry.path();
            let entry_meta = std::fs::symlink_metadata(entry_path)
                .with_context(|| format!("inspecting staging entry {}", entry_path.display()))?;
            reject_symlink_or_reparse_meta(entry_path, &entry_meta)?;

            if entry.depth() == 0 {
                continue;
            }
            if entry_meta.file_type().is_file() {
                let rel = entry_path.strip_prefix(&abs_root).with_context(|| {
                    format!(
                        "computing relative path for {} under {}",
                        entry_path.display(),
                        abs_root.display()
                    )
                })?;
                let lower = normalize_relative_lower_key(rel)?;
                ensure!(
                    seen_lower_paths.insert(lower.clone()),
                    "case-insensitive path collision already exists in staging run: {}",
                    lower
                );
            } else if !entry_meta.file_type().is_dir() {
                bail!(
                    "unexpected non-regular filesystem entry in staging run: {}",
                    entry_path.display()
                );
            }
        }

        Ok(Self {
            root: abs_root,
            catalog_root: abs_catalog,
            seen_lower_paths,
        })
    }
}

/// Validates a catalog identifier (`provider` or `model_id`).
///
/// Rejects empty values, `.` and `..`, values over 128 bytes, leading/trailing whitespace or dots,
/// `/`, `\`, `:`, `\0`, uppercase letters, anything outside `^[a-z0-9][a-z0-9._-]*$`, trailing `.`
/// or space, and Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`..`COM9`,
/// `LPT1`..`LPT9`, bare or before a `.` such as `con.yaml` or `nul.txt`).
pub fn validate_catalog_identifier(value: &str) -> Result<()> {
    if value.is_empty() {
        bail!("catalog identifier must not be empty");
    }
    if value.len() > MAX_IDENTIFIER_BYTES {
        bail!(
            "catalog identifier exceeds {} bytes: {} bytes",
            MAX_IDENTIFIER_BYTES,
            value.len()
        );
    }
    if value == "." || value == ".." {
        bail!("catalog identifier must not be '.' or '..'");
    }
    if value.starts_with(char::is_whitespace)
        || value.ends_with(char::is_whitespace)
        || value.starts_with('.')
        || value.ends_with('.')
    {
        bail!("catalog identifier must not have leading/trailing whitespace or dots");
    }
    if value
        .bytes()
        .any(|b| b == b'/' || b == b'\\' || b == b':' || b == 0)
    {
        bail!("catalog identifier contains forbidden path or stream separator");
    }

    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        bail!("catalog identifier must begin with lowercase ASCII letter or digit");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        bail!("catalog identifier must match ^[a-z0-9][a-z0-9._-]*$");
    }
    if is_windows_reserved_device_name(value) {
        bail!(
            "catalog identifier '{}' is a Windows reserved device name",
            value
        );
    }

    Ok(())
}

/// Validates `provider` and `model_id` and returns the relative candidate path
/// `models/<provider>/<model_id>.yaml`, verifying there are no traversal, root, or prefix
/// components.
pub fn validate_relative_candidate_path(provider: &str, model_id: &str) -> Result<PathBuf> {
    validate_catalog_identifier(provider).context("invalid provider identifier")?;
    validate_catalog_identifier(model_id).context("invalid model identifier")?;

    let mut rel = PathBuf::new();
    rel.push("models");
    rel.push(provider);
    rel.push(format!("{model_id}.yaml"));

    validate_relative_normal_path(&rel)?;
    Ok(rel)
}

/// Checks `root` itself and every existing prefix component of `root.join(rel)` using
/// `std::fs::symlink_metadata`, rejecting symlinks and (on Windows) `FILE_ATTRIBUTE_REPARSE_POINT`.
///
/// Missing trailing components are permitted (`NotFound` stops traversal for uncreated suffixes);
/// any other I/O error fails closed.
///
/// # Platform Limitations
///
/// On platforms without `openat2(RESOLVE_NO_SYMLINKS)`, path-based `std::fs` operations cannot
/// eliminate the TOCTOU window if a concurrent actor with write permissions replaces an already-
/// checked parent directory between this metadata check and a subsequent open. This check refuses
/// unsafe pre-existing targets rather than claiming impossible kernel-level race immunity.
pub fn reject_symlinks_and_reparse_points(root: &Path, rel: &Path) -> Result<()> {
    ensure!(!root.as_os_str().is_empty(), "root path must not be empty");
    ensure!(
        !rel.is_absolute(),
        "relative path must not be absolute: {}",
        rel.display()
    );
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => {}
            _ => bail!(
                "relative path contains non-normal component: {}",
                rel.display()
            ),
        }
    }

    if !check_no_symlink_or_reparse(root)? {
        return Ok(());
    }

    let mut current = root.to_path_buf();
    for comp in rel.components() {
        current.push(comp.as_os_str());
        if !check_no_symlink_or_reparse(&current)? {
            break;
        }
    }
    Ok(())
}

/// Writes `bytes` to a brand-new file at `staging.root().join(rel_path)` with no-clobber
/// exclusive creation.
///
/// Enforces:
/// - `rel_path` is non-empty, relative, and contains only normal components
/// - No `:` (NTFS ADS), no trailing `.` or space, no Windows reserved device names
/// - No case-insensitive collision against previously written/loaded paths in `staging`
/// - No pre-existing symlinks or Windows reparse points on `staging.root()` or any prefix of
///   `rel_path`
/// - Safe step-by-step parent directory creation, verifying each directory is not a symlink or
///   reparse point
/// - Exclusive file creation via `OpenOptions::new().write(true).create_new(true)`, followed by
///   `write_all` and `sync_all()`
///
/// # Platform Limitations
///
/// On platforms without kernel `openat2(RESOLVE_NO_SYMLINKS)` (including standard `std::fs` on
/// Linux, macOS, and Windows), a concurrent process with write access to an existing parent
/// directory could theoretically rename or swap a directory component between the
/// `symlink_metadata` verification and `OpenOptions::create_new(true)`. Exclusive creation
/// (`O_CREAT | O_EXCL` / `CREATE_NEW`) prevents clobbering or following a symlink at the final file
/// path itself, and pre-flight metadata checks refuse unsafe pre-existing targets.
pub fn write_exclusive_new(
    staging: &mut StagingRoot,
    rel_path: &Path,
    bytes: &[u8],
) -> Result<PathBuf> {
    validate_relative_normal_path(rel_path)?;
    let lower_key = normalize_relative_lower_key(rel_path)?;
    ensure!(
        !staging.seen_lower_paths.contains(&lower_key),
        "refusing case-insensitive path collision in staging run: {}",
        lower_key
    );

    reject_symlinks_and_reparse_points(&staging.root, rel_path)?;

    // Ensure staging root exists and is a real directory.
    let root_meta = std::fs::symlink_metadata(&staging.root)
        .with_context(|| format!("inspecting staging root {}", staging.root.display()))?;
    reject_symlink_or_reparse_meta(&staging.root, &root_meta)?;
    ensure!(
        root_meta.file_type().is_dir(),
        "staging root {} is not a directory",
        staging.root.display()
    );

    let components: Vec<&std::ffi::OsStr> = rel_path
        .components()
        .map(|c| match c {
            Component::Normal(os) => os,
            _ => unreachable!("validated normal components above"),
        })
        .collect();
    let (file_component, parent_components) = components
        .split_last()
        .context("relative path must have at least one component")?;

    let mut current = staging.root.clone();
    for dir_comp in parent_components {
        current.push(dir_comp);
        ensure_dir_component_safe(&current)?;
    }

    let dest = current.join(file_component);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)
        .with_context(|| format!("exclusively creating staged file {}", dest.display()))?;

    let write_result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing and syncing staged file {}", dest.display()));

    if let Err(err) = write_result {
        drop(file);
        let _ = std::fs::remove_file(&dest);
        return Err(err);
    }

    staging.seen_lower_paths.insert(lower_key);
    Ok(dest)
}

/// Atomically creates a new file `dir.join(filename)` without overwriting an existing file.
///
/// Validates `filename` as a single normal component, verifies `dir` and `dir.join(filename)` have
/// no symlinks or Windows reparse points, refuses if the destination already exists, writes `bytes`
/// to a unique temporary file in `dir` via `create_new(true)` + `sync_all()`, and atomically
/// renames the temporary file to `dir.join(filename)`.
pub fn write_atomic_file(dir: &Path, filename: &str, bytes: &[u8]) -> Result<PathBuf> {
    write_atomic_impl(dir, filename, bytes, false)
}

/// Atomically writes or replaces `dir.join(filename)` for explicit state transitions (such as
/// updating a staging manifest).
///
/// Validates `filename` as a single normal component, verifies `dir` is a safe non-symlink/
/// non-reparse directory, ensures any existing target at `dir.join(filename)` is a regular file (not
/// a symlink, reparse point, or directory), writes `bytes` to a unique temporary file in `dir` via
/// `create_new(true)` + `sync_all()`, and atomically renames over `dir.join(filename)`.
pub fn write_atomic_replace(dir: &Path, filename: &str, bytes: &[u8]) -> Result<PathBuf> {
    write_atomic_impl(dir, filename, bytes, true)
}

/// Computes lowercase hex-encoded SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Walks `providers/`, `models/`, and `aliases.yaml` inside `catalog_root` in deterministic sorted
/// relative-path order, rejecting any symlinks or Windows reparse points, and computes per-file and
/// whole-snapshot SHA-256 digests.
pub fn compute_catalog_digest(catalog_root: &Path) -> Result<CatalogSnapshotDigest> {
    ensure!(
        !catalog_root.as_os_str().is_empty(),
        "catalog root path must not be empty"
    );

    let root_meta = std::fs::symlink_metadata(catalog_root)
        .with_context(|| format!("inspecting catalog root {}", catalog_root.display()))?;
    reject_symlink_or_reparse_meta(catalog_root, &root_meta)?;
    ensure!(
        root_meta.file_type().is_dir(),
        "catalog root {} is not a directory",
        catalog_root.display()
    );

    let mut collected: Vec<(String, PathBuf)> = Vec::new();

    for subdir_name in ["providers", "models"] {
        let subdir = catalog_root.join(subdir_name);
        if !check_no_symlink_or_reparse(&subdir)? {
            continue;
        }
        let subdir_meta = std::fs::symlink_metadata(&subdir)
            .with_context(|| format!("inspecting catalog directory {}", subdir.display()))?;
        ensure!(
            subdir_meta.file_type().is_dir(),
            "catalog path {} is not a directory",
            subdir.display()
        );

        for entry in WalkDir::new(&subdir).follow_links(false) {
            let entry =
                entry.with_context(|| format!("walking catalog directory {}", subdir.display()))?;
            let path = entry.path();
            let meta = std::fs::symlink_metadata(path)
                .with_context(|| format!("inspecting catalog entry {}", path.display()))?;
            reject_symlink_or_reparse_meta(path, &meta)?;

            if meta.file_type().is_dir() {
                continue;
            }
            ensure!(
                meta.file_type().is_file(),
                "refusing non-regular file inside catalog: {}",
                path.display()
            );

            let rel = path.strip_prefix(catalog_root).with_context(|| {
                format!(
                    "computing relative catalog path for {} under {}",
                    path.display(),
                    catalog_root.display()
                )
            })?;
            let rel_str = forward_slash_relative_path(rel)?;
            collected.push((rel_str, path.to_path_buf()));
        }
    }

    let aliases_path = catalog_root.join("aliases.yaml");
    if check_no_symlink_or_reparse(&aliases_path)? {
        let meta = std::fs::symlink_metadata(&aliases_path)
            .with_context(|| format!("inspecting {}", aliases_path.display()))?;
        ensure!(
            meta.file_type().is_file(),
            "catalog aliases path {} is not a regular file",
            aliases_path.display()
        );
        collected.push(("aliases.yaml".to_string(), aliases_path));
    }

    collected.sort_by(|a, b| a.0.cmp(&b.0));

    let mut root_hasher = Sha256::new();
    let mut files = Vec::with_capacity(collected.len());

    for (rel_path, full_path) in collected {
        let bytes = std::fs::read(&full_path)
            .with_context(|| format!("reading catalog file {}", full_path.display()))?;
        let file_sha256 = sha256_hex(&bytes);
        let byte_len = bytes.len() as u64;

        root_hasher.update((rel_path.len() as u64).to_le_bytes());
        root_hasher.update(rel_path.as_bytes());
        root_hasher.update(file_sha256.as_bytes());

        files.push(CatalogFileDigest {
            relative_path: rel_path,
            sha256: file_sha256,
            byte_len,
        });
    }

    Ok(CatalogSnapshotDigest {
        sha256: hex::encode(root_hasher.finalize()),
        file_count: files.len(),
        files,
    })
}

fn write_atomic_impl(
    dir: &Path,
    filename: &str,
    bytes: &[u8],
    allow_replace: bool,
) -> Result<PathBuf> {
    validate_single_filename_component(filename)?;
    ensure!(
        !dir.as_os_str().is_empty(),
        "target directory must not be empty"
    );

    let dir_meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("inspecting target directory {}", dir.display()))?;
    reject_symlink_or_reparse_meta(dir, &dir_meta)?;
    ensure!(
        dir_meta.file_type().is_dir(),
        "target directory {} is not a directory",
        dir.display()
    );

    let target = dir.join(filename);
    match std::fs::symlink_metadata(&target) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(&target, &meta)?;
            if !allow_replace {
                bail!("destination file already exists: {}", target.display());
            }
            ensure!(
                meta.file_type().is_file(),
                "cannot replace non-regular target {}",
                target.display()
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err)
                .with_context(|| format!("inspecting target path {}", target.display()));
        }
    }

    let (temp_path, mut temp_file) = create_unique_temp_file(dir)?;
    let write_res = temp_file
        .write_all(bytes)
        .and_then(|()| temp_file.sync_all())
        .with_context(|| format!("writing temporary file {}", temp_path.display()));
    drop(temp_file);

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&temp_path, &target) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err).with_context(|| {
            format!(
                "atomically renaming {} to {}",
                temp_path.display(),
                target.display()
            )
        });
    }

    #[cfg(unix)]
    if let Ok(dir_handle) = std::fs::File::open(dir) {
        let _ = dir_handle.sync_all();
    }

    Ok(target)
}

fn create_unique_temp_file(dir: &Path) -> Result<(PathBuf, std::fs::File)> {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    for _ in 0..TEMP_CREATE_MAX_ATTEMPTS {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_name = format!(".almanac-tmp.{pid}.{nanos}.{seq}");
        let temp_path = dir.join(&temp_name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("creating temp file {}", temp_path.display()));
            }
        }
    }

    bail!(
        "exhausted {} attempts creating unique temporary file in {}",
        TEMP_CREATE_MAX_ATTEMPTS,
        dir.display()
    )
}

/// Validates an existing staging run directory basename (`run-<run_id>`) and returns the
/// validated `<run_id>` suffix.
pub fn validate_existing_run_dir_name(dir_name: &str) -> Result<&str> {
    validate_single_filename_component(dir_name)?;
    let run_id = dir_name.strip_prefix("run-").with_context(|| {
        format!(
            "staging run directory '{}' must start with 'run-'",
            dir_name
        )
    })?;
    let expected_dir_name = validate_run_id_dir_name(run_id)?;
    ensure!(
        expected_dir_name == dir_name,
        "staging run directory '{}' does not match expected '{}'",
        dir_name,
        expected_dir_name
    );
    Ok(run_id)
}

/// Verifies that `dir` and all of its existing path components are real non-symlink, non-reparse
/// directories.
pub fn verify_existing_dir_and_ancestors_no_symlinks(dir: &Path) -> Result<()> {
    ensure!(
        !dir.as_os_str().is_empty(),
        "directory path must not be empty"
    );
    if let Some(s) = dir.to_str() {
        ensure!(!s.contains('\0'), "directory path contains NUL byte");
    }
    #[cfg(windows)]
    {
        let mut comps = dir.components();
        if let Some(Component::Prefix(_)) = comps.next() {
            ensure!(
                matches!(comps.next(), Some(Component::RootDir)),
                "ambiguous drive-relative path without root is not supported: {}",
                dir.display()
            );
        }
    }

    let mut cur = PathBuf::new();
    let mut checked_any = false;
    let first_comp = dir.components().next();
    if matches!(
        first_comp,
        Some(Component::Normal(_)) | Some(Component::ParentDir)
    ) {
        check_existing_dir_component(Path::new("."))?;
        checked_any = true;
    }

    for comp in dir.components() {
        match comp {
            Component::Prefix(p) => {
                cur.push(p.as_os_str());
            }
            Component::RootDir => {
                cur.push(comp.as_os_str());
                check_existing_dir_component(&cur)?;
                checked_any = true;
            }
            Component::CurDir => {
                if cur.as_os_str().is_empty() {
                    cur.push(".");
                    check_existing_dir_component(&cur)?;
                    checked_any = true;
                }
            }
            Component::ParentDir => {
                cur.push("..");
                check_existing_dir_component(&cur)?;
                checked_any = true;
            }
            Component::Normal(seg) => {
                cur.push(seg);
                check_existing_dir_component(&cur)?;
                checked_any = true;
            }
        }
    }

    ensure!(
        checked_any,
        "directory path '{}' has no verifiable components",
        dir.display()
    );
    check_existing_dir_component(dir)
}

/// Atomically creates a brand-new temporary staging parent directory outside `catalog_root`.
///
/// Validates `dir` and `catalog_root` are non-empty and isolated, ensures `dir`'s parent
/// directory and its existing ancestors contain no symlinks or Windows reparse points, creates
/// `dir` exclusively via `std::fs::create_dir` (failing with `AlreadyExists` if present), and
/// verifies the created directory is a real non-symlink, non-reparse directory. Returns the
/// normalized absolute lexical path of the created directory.
pub(crate) fn create_exclusive_temp_parent_dir(dir: &Path, catalog_root: &Path) -> Result<PathBuf> {
    ensure!(
        !dir.as_os_str().is_empty(),
        "temporary parent directory path must not be empty"
    );
    ensure!(
        !catalog_root.as_os_str().is_empty(),
        "catalog root path must not be empty"
    );
    ensure!(
        matches!(dir.components().next_back(), Some(Component::Normal(_))),
        "temporary parent directory path must end with a normal directory name: {}",
        dir.display()
    );

    check_catalog_root_safe_if_exists(catalog_root)?;
    verify_isolated_from_catalog(dir, catalog_root)?;

    let raw_parent = dir
        .parent()
        .with_context(|| format!("temporary parent directory {} has no parent", dir.display()))?;
    let parent = if raw_parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        raw_parent
    };
    let dir_name = dir.file_name().with_context(|| {
        format!(
            "temporary parent directory {} has no directory name",
            dir.display()
        )
    })?;

    ensure_safe_parent_directory(parent)?;
    verify_existing_dir_and_ancestors_no_symlinks(parent)?;

    let target = parent.join(dir_name);
    verify_isolated_from_catalog(&target, catalog_root)?;

    std::fs::create_dir(&target).with_context(|| {
        format!(
            "exclusively creating temporary parent directory {}",
            target.display()
        )
    })?;

    let meta = match std::fs::symlink_metadata(&target) {
        Ok(meta) => meta,
        Err(err) => {
            let _ = std::fs::remove_dir(&target);
            return Err(err).with_context(|| {
                format!("verifying temporary parent directory {}", target.display())
            });
        }
    };
    if let Err(err) = reject_symlink_or_reparse_meta(&target, &meta) {
        let _ = std::fs::remove_dir(&target);
        return Err(err);
    }
    if !meta.file_type().is_dir() {
        let _ = std::fs::remove_dir(&target);
        bail!(
            "created temporary parent path {} is not a directory",
            target.display()
        );
    }

    to_absolute_lexical(&target)
}

fn validate_run_id_dir_name(run_id: &str) -> Result<String> {
    if run_id.is_empty() {
        bail!("run_id must not be empty");
    }
    if run_id.len() > MAX_RUN_ID_BYTES {
        bail!(
            "run_id exceeds {} bytes: {} bytes",
            MAX_RUN_ID_BYTES,
            run_id.len()
        );
    }
    if run_id == "." || run_id == ".." || run_id.contains("..") {
        bail!("run_id must not contain traversal segments");
    }
    if run_id.starts_with(char::is_whitespace)
        || run_id.ends_with(char::is_whitespace)
        || run_id.starts_with('.')
        || run_id.ends_with('.')
    {
        bail!("run_id must not have leading/trailing whitespace or dots");
    }
    if !run_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        bail!("run_id contains invalid characters; only [A-Za-z0-9._-] allowed");
    }
    let dir_name = format!("run-{run_id}");
    validate_single_filename_component(&dir_name)?;
    Ok(dir_name)
}

fn validate_single_filename_component(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("filename must not be empty");
    }
    if name.len() > MAX_FILENAME_BYTES {
        bail!(
            "filename exceeds {} bytes: {} bytes",
            MAX_FILENAME_BYTES,
            name.len()
        );
    }
    if name == "." || name == ".." {
        bail!("filename must not be '.' or '..'");
    }
    if name
        .bytes()
        .any(|b| b == b'/' || b == b'\\' || b == b':' || b == 0 || b < 0x20 || b == 0x7f)
    {
        bail!("filename contains forbidden path, stream, or control character");
    }
    if name.ends_with('.') || name.ends_with(' ') || name.starts_with(char::is_whitespace) {
        bail!("filename must not have leading whitespace or trailing dot/space");
    }
    if is_windows_reserved_device_name(name) {
        bail!("filename '{}' is a Windows reserved device name", name);
    }

    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("filename '{}' is not a single normal path component", name),
    }
}

fn validate_relative_normal_path(rel_path: &Path) -> Result<()> {
    ensure!(
        !rel_path.as_os_str().is_empty(),
        "relative path must not be empty"
    );
    ensure!(
        !rel_path.is_absolute(),
        "path must be relative, got {}",
        rel_path.display()
    );

    let mut count = 0usize;
    for comp in rel_path.components() {
        match comp {
            Component::Normal(os_str) => {
                let s = os_str.to_str().with_context(|| {
                    format!(
                        "path component is not valid UTF-8 in {}",
                        rel_path.display()
                    )
                })?;
                validate_single_filename_component(s).with_context(|| {
                    format!("invalid path component '{}' in {}", s, rel_path.display())
                })?;
                count += 1;
            }
            _ => bail!(
                "path {} contains forbidden non-normal component",
                rel_path.display()
            ),
        }
    }

    ensure!(
        count > 0,
        "relative path must contain at least one component"
    );
    Ok(())
}

fn normalize_relative_lower_key(rel_path: &Path) -> Result<String> {
    Ok(forward_slash_relative_path(rel_path)?.to_ascii_lowercase())
}

fn forward_slash_relative_path(rel_path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(os_str) => {
                let s = os_str.to_str().with_context(|| {
                    format!("non-UTF-8 path component in {}", rel_path.display())
                })?;
                parts.push(s);
            }
            _ => bail!(
                "non-normal component in relative path {}",
                rel_path.display()
            ),
        }
    }
    ensure!(!parts.is_empty(), "empty relative path");
    Ok(parts.join("/"))
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    if stem.eq_ignore_ascii_case("CON")
        || stem.eq_ignore_ascii_case("PRN")
        || stem.eq_ignore_ascii_case("AUX")
        || stem.eq_ignore_ascii_case("NUL")
    {
        return true;
    }

    if stem.len() == 4 {
        let bytes = stem.as_bytes();
        let digit = bytes[3];
        if (b'1'..=b'9').contains(&digit) {
            let prefix = &stem[..3];
            return prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT");
        }
    }

    false
}

fn check_existing_dir_component(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)
        .with_context(|| format!("inspecting directory component {}", path.display()))?;
    reject_symlink_or_reparse_meta(path, &meta)?;
    ensure!(
        meta.file_type().is_dir(),
        "expected directory at {}, found non-directory",
        path.display()
    );
    Ok(())
}

fn check_no_symlink_or_reparse(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(path, &meta)?;
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err).with_context(|| format!("inspecting metadata for {}", path.display())),
    }
}

/// Rejects symlinks and (on Windows) NTFS reparse points / junctions for `meta` at `path`.
pub fn reject_symlink_or_reparse_meta(path: &Path, meta: &std::fs::Metadata) -> Result<()> {
    if meta.file_type().is_symlink() {
        bail!("refusing symlink at {}", path.display());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            bail!(
                "refusing Windows reparse point / junction at {}",
                path.display()
            );
        }
    }
    Ok(())
}

fn ensure_dir_component_safe(dir: &Path) -> Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(dir, &meta)?;
            ensure!(
                meta.file_type().is_dir(),
                "expected directory at {}, found non-directory",
                dir.display()
            );
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            match std::fs::create_dir(dir) {
                Ok(()) => {}
                Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_err) => {
                    return Err(create_err)
                        .with_context(|| format!("creating directory {}", dir.display()));
                }
            }
            let meta = std::fs::symlink_metadata(dir)
                .with_context(|| format!("verifying directory {}", dir.display()))?;
            reject_symlink_or_reparse_meta(dir, &meta)?;
            ensure!(
                meta.file_type().is_dir(),
                "expected directory at {}, found non-directory",
                dir.display()
            );
            Ok(())
        }
        Err(err) => Err(err).with_context(|| format!("inspecting directory {}", dir.display())),
    }
}

fn ensure_safe_parent_directory(dir: &Path) -> Result<()> {
    if check_no_symlink_or_reparse(dir)? {
        let meta = std::fs::symlink_metadata(dir)
            .with_context(|| format!("inspecting staging parent {}", dir.display()))?;
        ensure!(
            meta.file_type().is_dir(),
            "staging parent {} exists and is not a directory",
            dir.display()
        );
        return Ok(());
    }

    // Create missing directories starting from the canonicalized deepest existing ancestor
    // so symlinks in uncreated suffixes are never traversed blindly.
    let abs = to_absolute_lexical(dir)?;
    let mut missing: Vec<OsString> = Vec::new();
    let mut probe = abs;

    let mut current = loop {
        match std::fs::symlink_metadata(&probe) {
            Ok(meta) => {
                reject_symlink_or_reparse_meta(&probe, &meta)?;
                ensure!(
                    meta.file_type().is_dir(),
                    "staging ancestor {} is not a directory",
                    probe.display()
                );
                let canon = std::fs::canonicalize(&probe)
                    .with_context(|| format!("canonicalizing {}", probe.display()))?;
                break normalize_lexical_only(&canon)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let name = probe
                    .file_name()
                    .with_context(|| format!("no existing ancestor found for {}", dir.display()))?;
                missing.push(name.to_os_string());
                ensure!(
                    probe.pop(),
                    "no existing ancestor found for {}",
                    dir.display()
                );
            }
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("inspecting staging ancestor {}", probe.display()));
            }
        }
    };

    for seg in missing.into_iter().rev() {
        current.push(seg);
        ensure_dir_component_safe(&current)?;
    }
    Ok(())
}

fn check_catalog_root_safe_if_exists(catalog_root: &Path) -> Result<()> {
    if check_no_symlink_or_reparse(catalog_root)? {
        let meta = std::fs::symlink_metadata(catalog_root)
            .with_context(|| format!("inspecting catalog root {}", catalog_root.display()))?;
        ensure!(
            meta.file_type().is_dir(),
            "catalog root {} is not a directory",
            catalog_root.display()
        );
    }
    Ok(())
}

fn verify_isolated_from_catalog(candidate: &Path, catalog_root: &Path) -> Result<()> {
    let lex_candidate = to_absolute_lexical(candidate)?;
    let lex_catalog = to_absolute_lexical(catalog_root)?;
    ensure!(
        !paths_overlap(&lex_candidate, &lex_catalog),
        "staging path {} must not be equal to, inside, or an ancestor of catalog root {} (lexical)",
        lex_candidate.display(),
        lex_catalog.display()
    );

    let canon_candidate = resolve_with_existing_canonical_anchors(candidate)?;
    let canon_catalog = resolve_with_existing_canonical_anchors(catalog_root)?;
    ensure!(
        !paths_overlap(&canon_candidate, &canon_catalog),
        "staging path {} (resolved {}) must not be equal to, inside, or an ancestor of catalog root {} (resolved {})",
        candidate.display(),
        canon_candidate.display(),
        catalog_root.display(),
        canon_catalog.display()
    );

    Ok(())
}

fn to_absolute_raw(path: &Path) -> Result<PathBuf> {
    ensure!(!path.as_os_str().is_empty(), "path must not be empty");
    if let Some(s) = path.to_str() {
        ensure!(!s.contains('\0'), "path contains NUL byte");
    }
    #[cfg(windows)]
    {
        let mut comps = path.components();
        if let Some(Component::Prefix(_)) = comps.next() {
            ensure!(
                matches!(comps.next(), Some(Component::RootDir)),
                "ambiguous drive-relative path without root is not supported: {}",
                path.display()
            );
        }
    }
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()
            .context("reading current working directory")?
            .join(path))
    }
}

fn to_absolute_lexical(path: &Path) -> Result<PathBuf> {
    let abs_raw = to_absolute_raw(path)?;
    normalize_lexical_only(&abs_raw)
}

fn normalize_lexical_only(path: &Path) -> Result<PathBuf> {
    let mut prefix: Option<std::path::PrefixComponent<'_>> = None;
    let mut has_root = false;
    let mut segments: Vec<&std::ffi::OsStr> = Vec::new();

    for comp in path.components() {
        match comp {
            Component::Prefix(p) => prefix = Some(p),
            Component::RootDir => has_root = true,
            Component::CurDir => {}
            Component::ParentDir => {
                segments.pop();
            }
            Component::Normal(s) => segments.push(s),
        }
    }

    let mut out = build_root_pathbuf(prefix, has_root);
    for seg in segments {
        out.push(seg);
    }
    Ok(out)
}

fn resolve_with_existing_canonical_anchors(path: &Path) -> Result<PathBuf> {
    let abs_raw = to_absolute_raw(path)?;
    let mut cur = PathBuf::new();
    let mut nonexistent_depth = 0usize;
    #[cfg(windows)]
    let mut pending_prefix: Option<std::path::Prefix<'_>> = None;

    for comp in abs_raw.components() {
        match comp {
            Component::Prefix(p) => {
                #[cfg(windows)]
                {
                    pending_prefix = Some(p.kind());
                }
                #[cfg(not(windows))]
                {
                    cur.push(p.as_os_str());
                }
            }
            Component::RootDir => {
                #[cfg(windows)]
                {
                    cur = match pending_prefix.take() {
                        Some(p) => prefix_to_pathbuf(p, true),
                        None => PathBuf::from(std::path::MAIN_SEPARATOR_STR),
                    };
                }
                #[cfg(not(windows))]
                {
                    cur.push(comp.as_os_str());
                }
            }
            Component::CurDir => {}
            Component::Normal(seg) => {
                #[cfg(windows)]
                if let Some(p) = pending_prefix.take() {
                    cur = prefix_to_pathbuf(p, false);
                }
                cur.push(seg);
                if nonexistent_depth > 0 {
                    nonexistent_depth += 1;
                } else {
                    match std::fs::symlink_metadata(&cur) {
                        Ok(_) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            nonexistent_depth = 1;
                        }
                        Err(err) => {
                            return Err(err).with_context(|| {
                                format!("inspecting path component {}", cur.display())
                            });
                        }
                    }
                }
            }
            Component::ParentDir => {
                if nonexistent_depth > 0 {
                    cur.pop();
                    nonexistent_depth -= 1;
                } else {
                    let canon = std::fs::canonicalize(&cur)
                        .with_context(|| format!("canonicalizing {}", cur.display()))?;
                    cur = normalize_lexical_only(&canon)?;
                    cur.pop();
                }
            }
        }
    }

    if nonexistent_depth == 0 {
        let canon = std::fs::canonicalize(&cur)
            .with_context(|| format!("canonicalizing {}", cur.display()))?;
        return normalize_lexical_only(&canon);
    }

    let mut tail: Vec<OsString> = Vec::with_capacity(nonexistent_depth);
    for _ in 0..nonexistent_depth {
        let name = cur
            .file_name()
            .with_context(|| format!("missing path tail segment on {}", cur.display()))?;
        tail.push(name.to_os_string());
        ensure!(
            cur.pop(),
            "failed to pop non-existent tail from {}",
            cur.display()
        );
    }

    let canon = std::fs::canonicalize(&cur)
        .with_context(|| format!("canonicalizing ancestor {}", cur.display()))?;
    let mut resolved = normalize_lexical_only(&canon)?;
    for seg in tail.into_iter().rev() {
        resolved.push(seg);
    }
    Ok(resolved)
}

fn build_root_pathbuf(prefix: Option<std::path::PrefixComponent<'_>>, has_root: bool) -> PathBuf {
    match prefix {
        #[cfg(windows)]
        Some(p) => prefix_to_pathbuf(p.kind(), has_root),
        #[cfg(not(windows))]
        Some(p) => {
            let mut out = PathBuf::from(p.as_os_str());
            if has_root {
                out.push(std::path::MAIN_SEPARATOR_STR);
            }
            out
        }
        None => {
            if has_root {
                PathBuf::from(std::path::MAIN_SEPARATOR_STR)
            } else {
                PathBuf::new()
            }
        }
    }
}

#[cfg(windows)]
fn prefix_to_pathbuf(prefix: std::path::Prefix<'_>, has_root: bool) -> PathBuf {
    use std::path::Prefix;
    match prefix {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
            let letter = (drive as char).to_ascii_uppercase();
            if has_root {
                PathBuf::from(format!("{letter}:\\"))
            } else {
                PathBuf::from(format!("{letter}:"))
            }
        }
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let s = server.to_string_lossy();
            let sh = share.to_string_lossy();
            if has_root {
                PathBuf::from(format!("\\\\{s}\\{sh}\\"))
            } else {
                PathBuf::from(format!("\\\\{s}\\{sh}"))
            }
        }
        Prefix::Verbatim(rest) => {
            let r = rest.to_string_lossy();
            if has_root {
                PathBuf::from(format!("\\\\?\\{r}\\"))
            } else {
                PathBuf::from(format!("\\\\?\\{r}"))
            }
        }
        Prefix::DeviceNS(dev) => {
            let d = dev.to_string_lossy();
            if has_root {
                PathBuf::from(format!("\\\\.\\{d}\\"))
            } else {
                PathBuf::from(format!("\\\\.\\{d}"))
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum NormalizedComp {
    Root,
    #[cfg(windows)]
    Prefix(String),
    #[cfg(any(windows, target_os = "macos"))]
    NormalCi(String),
    #[cfg(not(any(windows, target_os = "macos")))]
    NormalCs(OsString),
}

fn comparable_components(path: &Path) -> Vec<NormalizedComp> {
    path.components()
        .filter_map(|comp| match comp {
            #[cfg(windows)]
            Component::Prefix(p) => Some(NormalizedComp::Prefix(
                p.as_os_str().to_string_lossy().to_lowercase(),
            )),
            #[cfg(not(windows))]
            Component::Prefix(_) => None,
            Component::RootDir => Some(NormalizedComp::Root),
            Component::Normal(s) => {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    Some(NormalizedComp::NormalCi(s.to_string_lossy().to_lowercase()))
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    Some(NormalizedComp::NormalCs(s.to_os_string()))
                }
            }
            Component::CurDir | Component::ParentDir => None,
        })
        .collect()
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let ca = comparable_components(a);
    let cb = comparable_components(b);
    if ca.len() <= cb.len() {
        ca == cb[..ca.len()]
    } else {
        cb == ca[..cb.len()]
    }
}

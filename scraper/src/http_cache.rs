//! Bounded, integrity-checked on-disk conditional HTTP representation cache.
//!
//! Stores only response validators (`etag`, `last_modified`, `content_type`),
//! response `body`, SHA-256 integrity digests, and timestamps. Request headers
//! and credentials are never persisted.

use crate::sources::SourceDescriptor;
use crate::staging_fs::{reject_symlinks_and_reparse_points, sha256_hex, write_atomic_replace};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

/// Cache key identifying one provider source endpoint and normalized config.
///
/// Only the SHA-256 `config_digest` (which hashes header *names*, never header
/// values) is stored so persisted metadata never leaks secret credentials.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ConditionalCacheKey {
    pub provider_id: String,
    pub source_id: String,
    pub url: String,
    pub config_digest: String,
}

impl ConditionalCacheKey {
    pub fn new(
        provider_id: impl Into<String>,
        source_id: impl Into<String>,
        url: impl Into<String>,
        config_digest: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            source_id: source_id.into(),
            url: url.into(),
            config_digest: config_digest.into(),
        }
    }

    pub fn from_source(source: &SourceDescriptor, url: &str) -> Self {
        Self {
            provider_id: source.provider_id.clone(),
            source_id: source.source_id.clone(),
            url: url.to_string(),
            config_digest: source_config_digest(source),
        }
    }

    /// Computes a deterministic 64-character lowercase SHA-256 hex digest.
    pub fn key_hash(&self) -> String {
        let mut hasher = Sha256::new();
        for part in [
            self.provider_id.as_str(),
            self.source_id.as_str(),
            self.url.as_str(),
            self.config_digest.as_str(),
        ] {
            hash_length_prefixed(&mut hasher, part.as_bytes());
        }
        hex::encode(hasher.finalize())
    }
}

/// Computes a deterministic SHA-256 digest of non-secret source configuration
/// and configured request header *names* (never header values).
pub fn source_config_digest(source: &SourceDescriptor) -> String {
    let mut hasher = Sha256::new();
    hash_length_prefixed(&mut hasher, source.kind.as_str().as_bytes());
    hash_length_prefixed(&mut hasher, source.authority.as_str().as_bytes());
    hash_length_prefixed(&mut hasher, source.parser_id.as_bytes());
    hash_length_prefixed(&mut hasher, source.parser_version.as_bytes());
    hash_length_prefixed(&mut hasher, source.coverage_expectation.as_str().as_bytes());
    hasher.update([u8::from(source.allow_redirects_within_allowed_hosts)]);

    let mut hosts: Vec<String> = source
        .allowed_hosts
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    hosts.sort();
    hosts.dedup();
    hasher.update((hosts.len() as u64).to_le_bytes());
    for host in &hosts {
        hash_length_prefixed(&mut hasher, host.as_bytes());
    }

    let policy_json = serde_json::to_string(&source.follow_policy).unwrap_or_default();
    hash_length_prefixed(&mut hasher, policy_json.as_bytes());

    let mut header_names: Vec<String> = source
        .request_headers
        .iter()
        .map(|(name, _)| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    header_names.sort();
    header_names.dedup();
    hasher.update((header_names.len() as u64).to_le_bytes());
    for name in &header_names {
        hash_length_prefixed(&mut hasher, name.as_bytes());
    }

    hex::encode(hasher.finalize())
}

/// Cached HTTP representation with integrity checksum and preserved prior
/// independent verification timestamp (never promoted from `retrieved_at`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedRepresentation {
    pub key_hash: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub body: String,
    pub body_sha256: String,
    pub retrieved_at: String,
    pub prior_verified_at: Option<String>,
}

impl CachedRepresentation {
    pub fn new(
        key: &ConditionalCacheKey,
        etag: Option<String>,
        last_modified: Option<String>,
        content_type: Option<String>,
        body: String,
        retrieved_at: String,
        prior_verified_at: Option<String>,
    ) -> Self {
        let body_sha256 = sha256_hex(body.as_bytes());
        Self {
            key_hash: key.key_hash(),
            etag,
            last_modified,
            content_type,
            body,
            body_sha256,
            retrieved_at,
            prior_verified_at,
        }
    }

    /// Verifies that `key_hash`, `body_sha256`, `retrieved_at`, and optional
    /// HTTP metadata values are intact and safe.
    pub fn validate(&self, expected_key: &ConditionalCacheKey) -> Result<()> {
        let expected_hash = expected_key.key_hash();
        ensure!(
            is_valid_sha256_hex(&self.key_hash),
            "cached representation has malformed key_hash"
        );
        ensure!(
            self.key_hash == expected_hash,
            "cached representation key_hash mismatch"
        );
        ensure!(
            is_valid_sha256_hex(&self.body_sha256),
            "cached representation has malformed body_sha256"
        );
        let actual_body_sha256 = sha256_hex(self.body.as_bytes());
        ensure!(
            self.body_sha256 == actual_body_sha256,
            "cached representation body_sha256 mismatch"
        );
        ensure!(
            !self.retrieved_at.trim().is_empty(),
            "cached representation has empty retrieved_at"
        );
        validate_header_value_opt("etag", self.etag.as_deref())?;
        validate_header_value_opt("last_modified", self.last_modified.as_deref())?;
        validate_header_value_opt("content_type", self.content_type.as_deref())?;
        Ok(())
    }
}

/// Conditional representation cache contract for HTTP `If-None-Match` /
/// `If-Modified-Since` and `304 Not Modified` verification.
pub trait ConditionalCache: Send + Sync {
    fn load(&self, key: &ConditionalCacheKey) -> Result<Option<CachedRepresentation>>;
    fn store(&self, key: &ConditionalCacheKey, entry: &CachedRepresentation) -> Result<()>;
    fn remove(&self, key: &ConditionalCacheKey) -> Result<()>;
}

/// Size and entry caps enforced by [`BoundedDiskConditionalCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskCacheLimits {
    pub max_entries: usize,
    pub max_entry_bytes: usize,
    pub max_total_bytes: usize,
}

impl Default for DiskCacheLimits {
    fn default() -> Self {
        Self {
            max_entries: 256,
            max_entry_bytes: 2 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Bounded on-disk conditional cache storing `<key_hash>.json` files with
/// atomic replacement, symlink/reparse point rejection, and SHA-256 checks.
#[derive(Debug)]
pub struct BoundedDiskConditionalCache {
    root: PathBuf,
    limits: DiskCacheLimits,
    lock: Mutex<()>,
}

impl BoundedDiskConditionalCache {
    pub fn new(root: impl AsRef<Path>, limits: DiskCacheLimits) -> Result<Self> {
        let root_path = root.as_ref();
        ensure_safe_cache_dir(root_path)?;
        Ok(Self {
            root: root_path.to_path_buf(),
            limits,
            lock: Mutex::new(()),
        })
    }

    pub fn with_defaults(root: impl AsRef<Path>) -> Result<Self> {
        Self::new(root, DiskCacheLimits::default())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn limits(&self) -> DiskCacheLimits {
        self.limits
    }

    fn cache_filename(key: &ConditionalCacheKey) -> Result<(String, String)> {
        let key_hash = key.key_hash();
        ensure!(
            is_valid_sha256_hex(&key_hash),
            "computed cache key hash is invalid"
        );
        Ok((key_hash.clone(), format!("{key_hash}.json")))
    }

    fn lock_guard(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.lock
            .lock()
            .map_err(|_| anyhow::anyhow!("conditional cache lock poisoned"))
    }
}

impl ConditionalCache for BoundedDiskConditionalCache {
    fn load(&self, key: &ConditionalCacheKey) -> Result<Option<CachedRepresentation>> {
        let _guard = self.lock_guard()?;
        let (_key_hash, filename) = Self::cache_filename(key)?;
        let rel = Path::new(&filename);
        reject_symlinks_and_reparse_points(&self.root, rel)?;

        let path = self.root.join(rel);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("inspecting cache entry {}", path.display()));
            }
        };
        reject_symlink_or_reparse_meta(&path, &meta)?;
        ensure!(
            meta.file_type().is_file(),
            "cache entry {} is not a regular file",
            path.display()
        );
        ensure!(
            meta.len() <= self.limits.max_entry_bytes as u64,
            "cache entry {} ({} bytes) exceeds max_entry_bytes ({})",
            path.display(),
            meta.len(),
            self.limits.max_entry_bytes
        );

        let bytes = std::fs::read(&path)
            .with_context(|| format!("reading cache entry {}", path.display()))?;
        ensure!(
            bytes.len() <= self.limits.max_entry_bytes,
            "cache entry {} ({} bytes) exceeds max_entry_bytes ({})",
            path.display(),
            bytes.len(),
            self.limits.max_entry_bytes
        );

        let entry: CachedRepresentation = serde_json::from_slice(&bytes)
            .with_context(|| format!("decoding cache entry {}", path.display()))?;
        entry.validate(key)?;
        Ok(Some(entry))
    }

    fn store(&self, key: &ConditionalCacheKey, entry: &CachedRepresentation) -> Result<()> {
        let _guard = self.lock_guard()?;
        ensure!(
            self.limits.max_entries > 0,
            "conditional cache max_entries is zero"
        );
        entry.validate(key)?;

        let encoded = serde_json::to_vec(entry).context("serializing cached representation")?;
        ensure!(
            encoded.len() <= self.limits.max_entry_bytes,
            "encoded cache entry ({} bytes) exceeds max_entry_bytes ({})",
            encoded.len(),
            self.limits.max_entry_bytes
        );
        ensure!(
            encoded.len() <= self.limits.max_total_bytes,
            "encoded cache entry ({} bytes) exceeds max_total_bytes ({})",
            encoded.len(),
            self.limits.max_total_bytes
        );

        ensure_safe_cache_dir(&self.root)?;
        let (_key_hash, filename) = Self::cache_filename(key)?;
        let rel = Path::new(&filename);
        reject_symlinks_and_reparse_points(&self.root, rel)?;

        let mut existing = collect_cache_entries(&self.root, Some(&filename))?;
        existing.sort_by(|a, b| {
            a.modified
                .cmp(&b.modified)
                .then_with(|| a.name.cmp(&b.name))
        });

        let mut other_count = existing.len();
        let mut other_bytes: usize = existing
            .iter()
            .fold(0usize, |acc, item| acc.saturating_add(item.len));

        for victim in existing {
            if other_count < self.limits.max_entries
                && other_bytes.saturating_add(encoded.len()) <= self.limits.max_total_bytes
            {
                break;
            }
            reject_symlinks_and_reparse_points(&self.root, Path::new(&victim.name))?;
            std::fs::remove_file(&victim.path)
                .with_context(|| format!("evicting cache entry {}", victim.path.display()))?;
            other_count = other_count.saturating_sub(1);
            other_bytes = other_bytes.saturating_sub(victim.len);
        }

        write_atomic_replace(&self.root, &filename, &encoded)?;
        Ok(())
    }

    fn remove(&self, key: &ConditionalCacheKey) -> Result<()> {
        let _guard = self.lock_guard()?;
        let (_key_hash, filename) = Self::cache_filename(key)?;
        let rel = Path::new(&filename);
        reject_symlinks_and_reparse_points(&self.root, rel)?;

        let path = self.root.join(rel);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                reject_symlink_or_reparse_meta(&path, &meta)?;
                ensure!(
                    meta.file_type().is_file(),
                    "cache entry {} is not a regular file",
                    path.display()
                );
                std::fs::remove_file(&path)
                    .with_context(|| format!("removing cache entry {}", path.display()))?;
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => {
                Err(err).with_context(|| format!("inspecting cache entry {}", path.display()))
            }
        }
    }
}

struct CacheEntryStat {
    name: String,
    path: PathBuf,
    len: usize,
    modified: SystemTime,
}

fn collect_cache_entries(
    root: &Path,
    exclude_filename: Option<&str>,
) -> Result<Vec<CacheEntryStat>> {
    let mut entries = Vec::new();
    for dir_entry in
        std::fs::read_dir(root).with_context(|| format!("listing cache dir {}", root.display()))?
    {
        let dir_entry =
            dir_entry.with_context(|| format!("reading cache dir entry in {}", root.display()))?;
        let path = dir_entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .with_context(|| format!("inspecting cache entry {}", path.display()))?;
        reject_symlink_or_reparse_meta(&path, &meta)?;
        if !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = dir_entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        if exclude_filename == Some(name.as_str()) {
            continue;
        }
        if !is_cache_json_filename(&name) {
            continue;
        }
        let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        entries.push(CacheEntryStat {
            name,
            path,
            len,
            modified,
        });
    }
    Ok(entries)
}

fn is_cache_json_filename(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    is_valid_sha256_hex(stem)
}

fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate_header_value_opt(label: &str, value: Option<&str>) -> Result<()> {
    if let Some(raw) = value {
        ensure!(
            !raw.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0),
            "cached {label} contains forbidden control characters"
        );
    }
    Ok(())
}

fn hash_length_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn ensure_safe_cache_dir(dir: &Path) -> Result<()> {
    ensure!(!dir.as_os_str().is_empty(), "cache path must not be empty");
    if let Some(s) = dir.to_str() {
        ensure!(!s.contains('\0'), "cache path contains NUL byte");
    }

    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(dir, &meta)?;
            ensure!(
                meta.file_type().is_dir(),
                "cache path {} exists and is not a directory",
                dir.display()
            );
            return Ok(());
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("inspecting cache dir {}", dir.display()));
        }
    }

    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .context("reading current working directory")?
            .join(dir)
    };

    let mut missing: Vec<OsString> = Vec::new();
    let mut probe = abs;
    let mut current = loop {
        match std::fs::symlink_metadata(&probe) {
            Ok(meta) => {
                reject_symlink_or_reparse_meta(&probe, &meta)?;
                ensure!(
                    meta.file_type().is_dir(),
                    "cache ancestor {} is not a directory",
                    probe.display()
                );
                break std::fs::canonicalize(&probe)
                    .with_context(|| format!("canonicalizing {}", probe.display()))?;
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
                    .with_context(|| format!("inspecting cache ancestor {}", probe.display()));
            }
        }
    };

    for seg in missing.into_iter().rev() {
        current.push(seg);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                reject_symlink_or_reparse_meta(&current, &meta)?;
                ensure!(
                    meta.file_type().is_dir(),
                    "cache directory component {} is not a directory",
                    current.display()
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(create_err) => {
                        return Err(create_err)
                            .with_context(|| format!("creating cache dir {}", current.display()));
                    }
                }
                let meta = std::fs::symlink_metadata(&current)
                    .with_context(|| format!("verifying cache dir {}", current.display()))?;
                reject_symlink_or_reparse_meta(&current, &meta)?;
                ensure!(
                    meta.file_type().is_dir(),
                    "created cache dir {} is not a directory",
                    current.display()
                );
            }
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("inspecting cache dir {}", current.display()));
            }
        }
    }

    Ok(())
}

fn reject_symlink_or_reparse_meta(path: &Path, meta: &std::fs::Metadata) -> Result<()> {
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

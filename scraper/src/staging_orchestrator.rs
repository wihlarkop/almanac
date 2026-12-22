//! BE-22 (#86) isolated candidate tree construction, full catalog validation,
//! publication-readiness orchestration, and staging recovery/inspection helpers.
//!
//! Safety guarantees:
//! - Never modifies `catalog_root` or `staging_run_dir` during validation.
//! - Reuses `crate::catalog_validate::validate_catalog_tree_detailed` as the single catalog validator.
//! - Fails closed on incomplete manifests, stale base catalog digests, candidate collisions/digest
//!   mismatches, symlinks / Windows reparse points, non-clean source receipts, or validation errors.
//! - Never publishes: readiness stops at `PublicationReadinessDecision::ReadyForHumanReview`, and a
//!   maintainer copies reviewed files into a normal branch by hand.

use crate::catalog_validate::{
    CatalogValidationOptions, CatalogValidationReport, validate_catalog_tree_detailed,
};
use crate::engine::FetchOutcome;
use crate::manifest::{
    BaseReconciliationReport, CANDIDATE_MANIFEST_FILENAME, CANDIDATE_MANIFEST_SCHEMA_VERSION,
    CandidateManifest, CandidateOperationType, reconcile_manifest_against_base,
};
use crate::sources::{SourceOutcome, SourceRunReceipt};
use crate::staging_fs::{
    STAGING_OWNERSHIP_MARKER_FILENAME, STAGING_OWNERSHIP_MARKER_SCHEMA_VERSION,
    STAGING_OWNERSHIP_OWNER, StagingOwnershipMarker, StagingRoot, compute_catalog_digest,
    create_exclusive_temp_parent_dir, reject_symlink_or_reparse_meta,
    reject_symlinks_and_reparse_points, sha256_hex, validate_catalog_identifier,
    validate_existing_run_dir_name, verify_existing_dir_and_ancestors_no_symlinks,
    write_exclusive_new,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

const ASSEMBLE_PREFIX: &str = ".almanac-assemble-";
const ASSEMBLE_PARENT_MAX_ATTEMPTS: usize = 16;
const TEMP_FILE_PREFIX: &str = ".almanac-tmp.";
const MAX_REPORTED_VALIDATION_ERRORS: usize = 20;

static ASSEMBLE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// High-level execution outcome classification for a staged scraper run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcomeKind {
    Failed,
    Partial,
    Blocked,
    Cancelled,
    NoDiscovery,
    NoChange,
    Candidates,
    Unsupported,
    NotRun,
}

impl RunOutcomeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Partial => "partial",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
            Self::NoDiscovery => "no_discovery",
            Self::NoChange => "no_change",
            Self::Candidates => "candidates",
            Self::Unsupported => "unsupported",
            Self::NotRun => "not_run",
        }
    }
}

impl fmt::Display for RunOutcomeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit staged candidate file descriptor supplied to tree assembly and validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedCandidateInput {
    pub relative_path: PathBuf,
    pub sha256: String,
    pub byte_len: u64,
    pub is_new_model: bool,
}

/// Inputs required to verify an isolated staging run against the current catalog tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateTreeValidationInput {
    pub run_id: String,
    pub catalog_root: PathBuf,
    pub staging_run_dir: PathBuf,
    pub expected_base_digest: String,
    pub candidates: Vec<StagedCandidateInput>,
    pub source_receipts: Vec<SourceRunReceipt>,
    pub manifest_complete: bool,
}

/// Publication-readiness decision produced after full assembled catalog validation.
///
/// `ReadyForHumanReview` only gates whether a run's staged candidate artifacts are eligible for
/// human review; nothing is published. `NoChanges` means no files were staged, which can still
/// accompany review queue entries for drift on existing catalog models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicationReadinessDecision {
    ReadyForHumanReview,
    NotEligible { reasons: Vec<String> },
    NoChanges,
}

/// Full outcome returned by `validate_staged_candidate_tree`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateValidationOutcome {
    pub run_status: RunOutcomeKind,
    pub base_digest_matched: bool,
    pub validation_report: CatalogValidationReport,
    pub verified_candidates: usize,
    pub readiness: PublicationReadinessDecision,
    pub blocking_reasons: Vec<String>,
}

/// Inspection summary for a single run directory discovered under a staging parent directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagingRunInspection {
    pub run_dir_name: String,
    pub run_dir: PathBuf,
    pub isolated_from_catalog: bool,
    pub manifest_present: bool,
    pub manifest_complete: bool,
    pub staged_file_count: usize,
    pub has_temp_artifacts: bool,
    pub incomplete: bool,
    pub inspection_error: Option<String>,
}

struct TempAssembledTree {
    owned_parent: PathBuf,
    staging: StagingRoot,
}

impl TempAssembledTree {
    fn create(staging_run_dir: &Path, catalog_root: &Path) -> Result<Self> {
        if let Some(parent_base) = staging_run_dir.parent()
            && !parent_base.as_os_str().is_empty()
            && let Ok(tree) = Self::try_create_in_base(parent_base, catalog_root)
        {
            return Ok(tree);
        }

        let fallback_base = std::env::temp_dir();
        Self::try_create_in_base(&fallback_base, catalog_root).with_context(|| {
            format!(
                "creating isolated temporary assembled catalog directory under {}",
                fallback_base.display()
            )
        })
    }

    fn try_create_in_base(base_dir: &Path, catalog_root: &Path) -> Result<Self> {
        let owned_parent = claim_exclusive_assemble_parent(base_dir, catalog_root)?;
        match StagingRoot::create_isolated(&owned_parent, catalog_root, "assembled") {
            Ok(staging) => Ok(Self {
                owned_parent,
                staging,
            }),
            Err(err) => {
                let _ = std::fs::remove_dir(&owned_parent);
                Err(err)
            }
        }
    }
}

impl Drop for TempAssembledTree {
    fn drop(&mut self) {
        let run_root = self.staging.root();
        let under_owned_parent = run_root != self.owned_parent.as_path()
            && run_root.starts_with(&self.owned_parent)
            && run_root.parent() == Some(self.owned_parent.as_path());

        if under_owned_parent {
            let run_safe = std::fs::symlink_metadata(run_root).is_ok_and(|meta| {
                reject_symlink_or_reparse_meta(run_root, &meta).is_ok() && meta.file_type().is_dir()
            }) && verify_existing_dir_and_ancestors_no_symlinks(run_root).is_ok();

            if run_safe {
                let _ = std::fs::remove_dir_all(run_root);
            }
        }

        let parent_safe = std::fs::symlink_metadata(&self.owned_parent).is_ok_and(|meta| {
            reject_symlink_or_reparse_meta(&self.owned_parent, &meta).is_ok()
                && meta.file_type().is_dir()
        }) && verify_existing_dir_and_ancestors_no_symlinks(&self.owned_parent)
            .is_ok();

        if parent_safe {
            let _ = std::fs::remove_dir(&self.owned_parent);
        }
    }
}

fn claim_exclusive_assemble_parent(base_dir: &Path, catalog_root: &Path) -> Result<PathBuf> {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    for _ in 0..ASSEMBLE_PARENT_MAX_ATTEMPTS {
        let seq = ASSEMBLE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir_name = format!("{ASSEMBLE_PREFIX}{pid}-{nanos}-{seq}");
        let candidate = base_dir.join(&dir_name);
        match create_exclusive_temp_parent_dir(&candidate, catalog_root) {
            Ok(owned_parent) => return Ok(owned_parent),
            Err(err) if is_already_exists_error(&err) => continue,
            Err(err) => return Err(err),
        }
    }

    bail!(
        "exhausted {} attempts creating exclusive temporary assembled parent directory under {}",
        ASSEMBLE_PARENT_MAX_ATTEMPTS,
        base_dir.display()
    )
}

fn is_already_exists_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_err| io_err.kind() == std::io::ErrorKind::AlreadyExists)
    })
}

/// Verifies an isolated staging run, assembles a temporary combined catalog tree outside
/// `catalog_root`, runs `validate_catalog_tree_detailed` on the full assembled tree, and computes
/// publication-readiness without modifying `catalog_root` or deleting partial candidate artifacts.
pub fn validate_staged_candidate_tree(
    input: &CandidateTreeValidationInput,
) -> Result<CandidateValidationOutcome> {
    ensure!(!input.run_id.trim().is_empty(), "run_id must not be empty");

    let staging_run = StagingRoot::open_existing_run(&input.staging_run_dir, &input.catalog_root)
        .with_context(|| {
        format!(
            "opening isolated staging run {}",
            input.staging_run_dir.display()
        )
    })?;

    let actual_base_digest = compute_catalog_digest(&input.catalog_root).with_context(|| {
        format!(
            "computing current catalog base digest for {}",
            input.catalog_root.display()
        )
    })?;
    let base_digest_matched = !input.expected_base_digest.is_empty()
        && actual_base_digest.sha256 == input.expected_base_digest;

    let mut assembled = TempAssembledTree::create(staging_run.root(), &input.catalog_root)?;
    copy_catalog_base_into_staging(&input.catalog_root, &mut assembled.staging)?;

    let verified_candidates = apply_verified_candidates(
        staging_run.root(),
        &input.candidates,
        &mut assembled.staging,
    )?;

    let validation_options = CatalogValidationOptions { check_urls: false };
    let validation_report =
        validate_catalog_tree_detailed(assembled.staging.root(), &validation_options)
            .with_context(|| {
                format!(
                    "validating assembled candidate catalog tree at {}",
                    assembled.staging.root().display()
                )
            })?
            .report;

    drop(assembled);

    let mut blocking_reasons = Vec::new();
    if !input.manifest_complete {
        blocking_reasons.push("staging manifest is incomplete".to_string());
    }
    if !base_digest_matched {
        blocking_reasons.push(format!(
            "catalog base digest mismatch (stale base): expected '{}', actual '{}'",
            input.expected_base_digest, actual_base_digest.sha256
        ));
    }

    collect_source_blocking_reasons(&input.source_receipts, &mut blocking_reasons);
    collect_validation_blocking_reasons(&validation_report, &mut blocking_reasons);

    let run_status = classify_run_outcome(
        input.manifest_complete,
        &input.source_receipts,
        verified_candidates,
    );

    let readiness = if !blocking_reasons.is_empty() {
        PublicationReadinessDecision::NotEligible {
            reasons: blocking_reasons.clone(),
        }
    } else if input.candidates.is_empty() {
        PublicationReadinessDecision::NoChanges
    } else {
        PublicationReadinessDecision::ReadyForHumanReview
    };

    Ok(CandidateValidationOutcome {
        run_status,
        base_digest_matched,
        validation_report,
        verified_candidates,
        readiness,
        blocking_reasons,
    })
}

/// Reconciles a [`CandidateManifest`] against `catalog_root` and runs full assembled catalog
/// validation via [`validate_staged_candidate_tree`], failing closed on any staleness,
/// collision, duplicate canonical ID, or validation defect.
pub fn validate_staged_manifest(
    manifest: &CandidateManifest,
    staging_root: &StagingRoot,
    catalog_root: &Path,
    source_receipts: &[SourceRunReceipt],
) -> Result<(BaseReconciliationReport, CandidateValidationOutcome)> {
    let reconciliation = reconcile_manifest_against_base(manifest, staging_root, catalog_root)?;
    let candidates: Vec<StagedCandidateInput> = manifest
        .candidates
        .iter()
        .map(|entry| StagedCandidateInput {
            relative_path: PathBuf::from(&entry.relative_path),
            sha256: entry.sha256.clone(),
            byte_len: entry.byte_len,
            is_new_model: entry.operation_type == CandidateOperationType::CreateNewModel,
        })
        .collect();

    let mut outcome = validate_staged_candidate_tree(&CandidateTreeValidationInput {
        run_id: manifest.run_id.clone(),
        catalog_root: catalog_root.to_path_buf(),
        staging_run_dir: staging_root.root().to_path_buf(),
        expected_base_digest: manifest.base_identity.snapshot_digest.sha256.clone(),
        candidates,
        source_receipts: source_receipts.to_vec(),
        manifest_complete: manifest.manifest_complete,
    })?;

    let mut extra_blockers = Vec::new();
    if reconciliation.stale_base {
        extra_blockers.extend(reconciliation.stale_reasons.iter().cloned());
    }
    extra_blockers.extend(reconciliation.collisions.iter().cloned());
    extra_blockers.extend(reconciliation.duplicate_model_ids.iter().cloned());
    extra_blockers.extend(reconciliation.disk_mismatches.iter().cloned());
    extra_blockers.extend(reconciliation.errors.iter().cloned());

    if !extra_blockers.is_empty() {
        for reason in extra_blockers {
            if !outcome.blocking_reasons.contains(&reason) {
                outcome.blocking_reasons.push(reason);
            }
        }
        outcome.readiness = PublicationReadinessDecision::NotEligible {
            reasons: outcome.blocking_reasons.clone(),
        };
    }

    Ok((reconciliation, outcome))
}

/// Inspects existing run directories inside `staging_parent`, detecting incomplete runs and
/// isolation/symlink anomalies without ever modifying `catalog_root` or the staging directories.
pub fn inspect_staging_parent(
    staging_parent: &Path,
    catalog_root: &Path,
) -> Result<Vec<StagingRunInspection>> {
    ensure!(
        !staging_parent.as_os_str().is_empty(),
        "staging_parent path must not be empty"
    );
    ensure!(
        !catalog_root.as_os_str().is_empty(),
        "catalog_root path must not be empty"
    );

    match std::fs::symlink_metadata(catalog_root) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(catalog_root, &meta)?;
            ensure!(
                meta.file_type().is_dir(),
                "catalog root {} is not a directory",
                catalog_root.display()
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err)
                .with_context(|| format!("inspecting catalog root {}", catalog_root.display()));
        }
    }

    let parent_meta = match std::fs::symlink_metadata(staging_parent) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(err).with_context(|| {
                format!("inspecting staging parent {}", staging_parent.display())
            });
        }
    };
    reject_symlink_or_reparse_meta(staging_parent, &parent_meta)?;
    ensure!(
        parent_meta.file_type().is_dir(),
        "staging parent {} is not a directory",
        staging_parent.display()
    );

    if is_same_or_inside_catalog(staging_parent, catalog_root)? {
        bail!(
            "staging parent {} must not be equal to or inside catalog root {}",
            staging_parent.display(),
            catalog_root.display()
        );
    }

    let mut inspections = Vec::new();
    let entries = std::fs::read_dir(staging_parent)
        .with_context(|| format!("reading staging parent {}", staging_parent.display()))?;

    for entry in entries {
        let entry = entry.with_context(|| {
            format!(
                "iterating staging parent entries in {}",
                staging_parent.display()
            )
        })?;
        let entry_path = entry.path();
        let entry_name = entry.file_name().to_string_lossy().into_owned();
        if entry_name.starts_with('.') {
            continue;
        }

        let meta = match std::fs::symlink_metadata(&entry_path) {
            Ok(meta) => meta,
            Err(err) => {
                inspections.push(StagingRunInspection {
                    run_dir_name: entry_name,
                    run_dir: entry_path,
                    isolated_from_catalog: false,
                    manifest_present: false,
                    manifest_complete: false,
                    staged_file_count: 0,
                    has_temp_artifacts: false,
                    incomplete: true,
                    inspection_error: Some(format!("failed to inspect entry metadata: {err}")),
                });
                continue;
            }
        };

        if let Err(err) = reject_symlink_or_reparse_meta(&entry_path, &meta) {
            inspections.push(StagingRunInspection {
                run_dir_name: entry_name,
                run_dir: entry_path,
                isolated_from_catalog: false,
                manifest_present: false,
                manifest_complete: false,
                staged_file_count: 0,
                has_temp_artifacts: false,
                incomplete: true,
                inspection_error: Some(err.to_string()),
            });
            continue;
        }

        if !meta.file_type().is_dir() {
            continue;
        }

        // If `staging_parent` is a shared parent directory that happens to sit alongside
        // `catalog_root`, skip `catalog_root` itself rather than treating it as a staging run.
        if is_same_path(&entry_path, catalog_root)? {
            continue;
        }

        inspections.push(inspect_run_directory(entry_name, entry_path, catalog_root));
    }

    inspections.sort_by(|a, b| a.run_dir_name.cmp(&b.run_dir_name));
    Ok(inspections)
}

/// Safely discards a single isolated staging run directory after failing closed on parent
/// symlink/reparse checks, run directory naming, isolation from `catalog_root`, verified Almanac
/// ownership, and strict allowed artifact inventory.
pub fn discard_staging_run(run_dir: &Path, catalog_root: &Path) -> Result<()> {
    ensure!(
        !run_dir.as_os_str().is_empty(),
        "staging run directory path must not be empty"
    );
    ensure!(
        !catalog_root.as_os_str().is_empty(),
        "catalog root path must not be empty"
    );
    ensure!(
        matches!(run_dir.components().next_back(), Some(Component::Normal(_))),
        "refusing to discard staging run path without a normal directory name: {}",
        run_dir.display()
    );

    let raw_parent = run_dir.parent().with_context(|| {
        format!(
            "refusing to discard path without a parent directory: {}",
            run_dir.display()
        )
    })?;
    let parent = if raw_parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        raw_parent
    };
    verify_existing_dir_and_ancestors_no_symlinks(parent).with_context(|| {
        format!(
            "verifying parent directory safety for staging run {}",
            run_dir.display()
        )
    })?;

    let dir_name = run_dir
        .file_name()
        .and_then(|n| n.to_str())
        .with_context(|| {
            format!(
                "staging run directory basename must be valid UTF-8: {}",
                run_dir.display()
            )
        })?;
    let expected_run_id = validate_existing_run_dir_name(dir_name).with_context(|| {
        format!(
            "refusing to discard non-run directory '{}' at {}",
            dir_name,
            run_dir.display()
        )
    })?;

    // Join parent and validated basename so `symlink_metadata` never sees a trailing slash or `/.`.
    let clean_run_dir = parent.join(dir_name);
    let staging =
        StagingRoot::open_existing_run(&clean_run_dir, catalog_root).with_context(|| {
            format!(
                "refusing to discard unverified or non-isolated staging run {}",
                run_dir.display()
            )
        })?;

    ensure!(
        staging.root().parent().is_some(),
        "refusing to discard filesystem root {}",
        staging.root().display()
    );
    ensure!(
        staging.root().file_name().and_then(|n| n.to_str()) == Some(dir_name),
        "staging run basename mismatch for {}",
        staging.root().display()
    );

    verify_staging_run_ownership(staging.root(), dir_name, expected_run_id)?;
    verify_discard_allowed_inventory(staging.root())?;

    std::fs::remove_dir_all(staging.root()).with_context(|| {
        format!(
            "removing isolated staging run directory {}",
            staging.root().display()
        )
    })?;
    Ok(())
}

fn verify_staging_run_ownership(
    staging_root: &Path,
    dir_name: &str,
    expected_run_id: &str,
) -> Result<()> {
    let mut has_verified_marker = false;
    let marker_path = staging_root.join(STAGING_OWNERSHIP_MARKER_FILENAME);
    match std::fs::symlink_metadata(&marker_path) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(&marker_path, &meta)?;
            ensure!(
                meta.file_type().is_file(),
                "staging ownership marker {} is not a regular file",
                marker_path.display()
            );
            let raw = std::fs::read(&marker_path).with_context(|| {
                format!("reading staging ownership marker {}", marker_path.display())
            })?;
            let marker: StagingOwnershipMarker =
                serde_json::from_slice(&raw).with_context(|| {
                    format!("parsing staging ownership marker {}", marker_path.display())
                })?;
            ensure!(
                marker.schema_version == STAGING_OWNERSHIP_MARKER_SCHEMA_VERSION,
                "unsupported staging ownership marker schema_version: {} (expected {})",
                marker.schema_version,
                STAGING_OWNERSHIP_MARKER_SCHEMA_VERSION
            );
            ensure!(
                marker.owner == STAGING_OWNERSHIP_OWNER,
                "unexpected staging ownership marker owner '{}' (expected '{}')",
                marker.owner,
                STAGING_OWNERSHIP_OWNER
            );
            ensure!(
                marker.run_dir_name == dir_name,
                "staging ownership marker run_dir_name '{}' does not match directory '{}'",
                marker.run_dir_name,
                dir_name
            );
            ensure!(
                marker.run_id == expected_run_id,
                "staging ownership marker run_id '{}' does not match expected '{}'",
                marker.run_id,
                expected_run_id
            );
            has_verified_marker = true;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "inspecting staging ownership marker {}",
                    marker_path.display()
                )
            });
        }
    }

    let has_verified_candidate_manifest = verify_optional_manifest_ownership(
        staging_root,
        CANDIDATE_MANIFEST_FILENAME,
        expected_run_id,
    )?;
    let _has_verified_legacy_manifest =
        verify_optional_manifest_ownership(staging_root, "manifest.json", expected_run_id)?;

    ensure!(
        has_verified_marker || has_verified_candidate_manifest,
        "refusing to discard staging run {}: missing verified Almanac ownership marker ({}) or candidate manifest ({})",
        staging_root.display(),
        STAGING_OWNERSHIP_MARKER_FILENAME,
        CANDIDATE_MANIFEST_FILENAME
    );

    Ok(())
}

fn verify_optional_manifest_ownership(
    staging_root: &Path,
    filename: &str,
    expected_run_id: &str,
) -> Result<bool> {
    let manifest_path = staging_root.join(filename);
    match std::fs::symlink_metadata(&manifest_path) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(&manifest_path, &meta)?;
            ensure!(
                meta.file_type().is_file(),
                "staging manifest {} is not a regular file",
                manifest_path.display()
            );
            let raw = std::fs::read(&manifest_path)
                .with_context(|| format!("reading staging manifest {}", manifest_path.display()))?;
            let manifest: CandidateManifest = serde_json::from_slice(&raw)
                .with_context(|| format!("parsing staging manifest {}", manifest_path.display()))?;
            ensure!(
                manifest.schema_version == CANDIDATE_MANIFEST_SCHEMA_VERSION,
                "unsupported staging manifest schema_version {} in {} (expected {})",
                manifest.schema_version,
                manifest_path.display(),
                CANDIDATE_MANIFEST_SCHEMA_VERSION
            );
            ensure!(
                manifest.run_id == expected_run_id,
                "staging manifest run_id '{}' in {} does not match expected '{}'",
                manifest.run_id,
                manifest_path.display(),
                expected_run_id
            );
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err)
            .with_context(|| format!("inspecting staging manifest {}", manifest_path.display())),
    }
}

fn verify_discard_allowed_inventory(staging_root: &Path) -> Result<()> {
    for entry in WalkDir::new(staging_root).follow_links(false) {
        let entry = entry.with_context(|| {
            format!(
                "walking staging run inventory in {}",
                staging_root.display()
            )
        })?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(path)
            .with_context(|| format!("inspecting staging entry {}", path.display()))?;
        reject_symlink_or_reparse_meta(path, &meta)?;

        if entry.depth() == 0 {
            ensure!(
                meta.file_type().is_dir(),
                "staging run root {} is not a directory",
                path.display()
            );
            continue;
        }

        ensure!(
            meta.file_type().is_file() || meta.file_type().is_dir(),
            "refusing non-regular entry in staging run: {}",
            path.display()
        );

        let rel = path.strip_prefix(staging_root).with_context(|| {
            format!(
                "computing relative path for {} under {}",
                path.display(),
                staging_root.display()
            )
        })?;
        let file_name = entry
            .file_name()
            .to_str()
            .with_context(|| format!("non-UTF-8 entry name in staging run: {}", path.display()))?;

        match (entry.depth(), meta.file_type().is_dir()) {
            (1, true) => {
                ensure!(
                    file_name == "models",
                    "refusing unrecognized directory '{}' at root of staging run {}",
                    file_name,
                    staging_root.display()
                );
            }
            (1, false) => {
                let allowed = file_name == STAGING_OWNERSHIP_MARKER_FILENAME
                    || file_name == CANDIDATE_MANIFEST_FILENAME
                    || file_name.starts_with(TEMP_FILE_PREFIX);
                ensure!(
                    allowed,
                    "refusing unrecognized root file '{}' in staging run {}",
                    file_name,
                    staging_root.display()
                );
            }
            (2, true) => {
                let mut comps = rel.components();
                let valid_parent = matches!(
                    (comps.next(), comps.next(), comps.next()),
                    (
                        Some(Component::Normal(top)),
                        Some(Component::Normal(provider)),
                        None
                    ) if top == "models" && provider == file_name
                );
                ensure!(
                    valid_parent,
                    "unexpected depth-2 directory '{}' in staging run {}",
                    rel.display(),
                    staging_root.display()
                );
                validate_catalog_identifier(file_name).with_context(|| {
                    format!(
                        "refusing invalid provider directory '{}' in staging run {}",
                        rel.display(),
                        staging_root.display()
                    )
                })?;
            }
            (2, false) => {
                bail!(
                    "refusing unexpected file '{}' at depth 2 in staging run {}",
                    rel.display(),
                    staging_root.display()
                );
            }
            (3, true) => {
                bail!(
                    "refusing unexpected nested directory '{}' in staging run {}",
                    rel.display(),
                    staging_root.display()
                );
            }
            (3, false) => {
                let mut comps = rel.components();
                let (
                    Some(Component::Normal(top)),
                    Some(Component::Normal(provider)),
                    Some(Component::Normal(leaf)),
                    None,
                ) = (comps.next(), comps.next(), comps.next(), comps.next())
                else {
                    bail!(
                        "unexpected depth-3 path structure '{}' in staging run {}",
                        rel.display(),
                        staging_root.display()
                    );
                };
                ensure!(
                    top == "models" && leaf == file_name,
                    "unexpected depth-3 path '{}' in staging run {}",
                    rel.display(),
                    staging_root.display()
                );
                let provider_str = provider.to_str().with_context(|| {
                    format!("non-UTF-8 provider directory in {}", rel.display())
                })?;
                validate_catalog_identifier(provider_str).with_context(|| {
                    format!(
                        "refusing invalid provider directory '{}' in staging run {}",
                        rel.display(),
                        staging_root.display()
                    )
                })?;

                let allowed_leaf = if file_name.starts_with(TEMP_FILE_PREFIX) {
                    true
                } else if let Some(model_id) = file_name.strip_suffix(".yaml") {
                    validate_catalog_identifier(model_id).is_ok()
                } else {
                    false
                };
                ensure!(
                    allowed_leaf,
                    "refusing unrecognized file '{}' under models/ in staging run {}",
                    rel.display(),
                    staging_root.display()
                );
            }
            (depth, _) => {
                bail!(
                    "refusing unexpected entry '{}' at depth {} in staging run {}",
                    rel.display(),
                    depth,
                    staging_root.display()
                );
            }
        }
    }

    Ok(())
}

fn copy_catalog_base_into_staging(
    catalog_root: &Path,
    assembled_staging: &mut StagingRoot,
) -> Result<()> {
    let root_meta = std::fs::symlink_metadata(catalog_root)
        .with_context(|| format!("inspecting catalog root {}", catalog_root.display()))?;
    reject_symlink_or_reparse_meta(catalog_root, &root_meta)?;
    ensure!(
        root_meta.file_type().is_dir(),
        "catalog root {} is not a directory",
        catalog_root.display()
    );

    for subdir_name in ["providers", "models", "schema"] {
        let subdir = catalog_root.join(subdir_name);
        let subdir_meta = match std::fs::symlink_metadata(&subdir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("inspecting catalog directory {}", subdir.display()));
            }
        };
        reject_symlink_or_reparse_meta(&subdir, &subdir_meta)?;
        ensure!(
            subdir_meta.file_type().is_dir(),
            "catalog path {} is not a directory",
            subdir.display()
        );

        let mut file_paths = Vec::new();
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
                    "computing relative path for {} under {}",
                    path.display(),
                    catalog_root.display()
                )
            })?;
            file_paths.push((rel.to_path_buf(), path.to_path_buf()));
        }

        file_paths.sort_by(|a, b| a.0.cmp(&b.0));
        for (rel, full_path) in file_paths {
            let bytes = std::fs::read(&full_path)
                .with_context(|| format!("reading catalog file {}", full_path.display()))?;
            write_exclusive_new(assembled_staging, &rel, &bytes).with_context(|| {
                format!("copying catalog file {} into assembled tree", rel.display())
            })?;
        }
    }

    let aliases_path = catalog_root.join("aliases.yaml");
    match std::fs::symlink_metadata(&aliases_path) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(&aliases_path, &meta)?;
            ensure!(
                meta.file_type().is_file(),
                "catalog aliases path {} is not a regular file",
                aliases_path.display()
            );
            let bytes = std::fs::read(&aliases_path)
                .with_context(|| format!("reading {}", aliases_path.display()))?;
            write_exclusive_new(assembled_staging, Path::new("aliases.yaml"), &bytes)
                .context("copying aliases.yaml into assembled tree")?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("inspecting {}", aliases_path.display()));
        }
    }

    Ok(())
}

fn apply_verified_candidates(
    staging_run_dir: &Path,
    candidates: &[StagedCandidateInput],
    assembled_staging: &mut StagingRoot,
) -> Result<usize> {
    let mut seen_candidate_keys = HashSet::with_capacity(candidates.len());
    let mut verified_count = 0usize;

    for candidate in candidates {
        let lower_key = validate_candidate_relative_path(&candidate.relative_path)?;
        ensure!(
            seen_candidate_keys.insert(lower_key.clone()),
            "duplicate or case-colliding candidate entry in validation input: {}",
            lower_key
        );

        reject_symlinks_and_reparse_points(staging_run_dir, &candidate.relative_path)?;
        let staged_file = staging_run_dir.join(&candidate.relative_path);
        let meta = std::fs::symlink_metadata(&staged_file).with_context(|| {
            format!("inspecting staged candidate file {}", staged_file.display())
        })?;
        reject_symlink_or_reparse_meta(&staged_file, &meta)?;
        ensure!(
            meta.file_type().is_file(),
            "staged candidate {} is not a regular file",
            staged_file.display()
        );

        let bytes = std::fs::read(&staged_file)
            .with_context(|| format!("reading staged candidate {}", staged_file.display()))?;
        let actual_byte_len = bytes.len() as u64;
        ensure!(
            actual_byte_len == candidate.byte_len,
            "staged candidate {} byte length mismatch: expected {}, got {}",
            candidate.relative_path.display(),
            candidate.byte_len,
            actual_byte_len
        );

        ensure!(
            candidate.sha256.len() == 64 && candidate.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "staged candidate {} has invalid expected sha256 digest '{}'",
            candidate.relative_path.display(),
            candidate.sha256
        );
        let actual_sha256 = sha256_hex(&bytes);
        ensure!(
            actual_sha256.eq_ignore_ascii_case(&candidate.sha256),
            "staged candidate {} sha256 mismatch: expected {}, got {}",
            candidate.relative_path.display(),
            candidate.sha256,
            actual_sha256
        );

        write_exclusive_new(assembled_staging, &candidate.relative_path, &bytes).with_context(
            || {
                format!(
                    "applying candidate {} to assembled catalog tree (collision or unsafe path)",
                    candidate.relative_path.display()
                )
            },
        )?;
        verified_count += 1;
    }

    Ok(verified_count)
}

fn validate_candidate_relative_path(rel_path: &Path) -> Result<String> {
    ensure!(
        !rel_path.as_os_str().is_empty(),
        "candidate relative path must not be empty"
    );
    ensure!(
        !rel_path.is_absolute(),
        "candidate path must be relative: {}",
        rel_path.display()
    );

    let mut parts = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(os_str) => {
                let s = os_str.to_str().with_context(|| {
                    format!(
                        "candidate path component is not valid UTF-8 in {}",
                        rel_path.display()
                    )
                })?;
                ensure!(
                    !s.is_empty()
                        && !s.bytes().any(|b| b == b'/'
                            || b == b'\\'
                            || b == b':'
                            || b < 0x20
                            || b == 0x7f)
                        && !s.starts_with(char::is_whitespace)
                        && !s.ends_with('.')
                        && !s.ends_with(' ')
                        && !is_windows_reserved_device_name(s),
                    "candidate path contains unsafe component '{}' in {}",
                    s,
                    rel_path.display()
                );
                parts.push(s);
            }
            _ => bail!(
                "candidate path {} contains forbidden non-normal component",
                rel_path.display()
            ),
        }
    }

    ensure!(
        !parts.is_empty(),
        "candidate path must contain at least one component"
    );

    if parts[0].eq_ignore_ascii_case("schema") {
        bail!(
            "candidate path {} cannot target schema directory",
            rel_path.display()
        );
    }
    if parts.len() == 1
        && (parts[0].eq_ignore_ascii_case(CANDIDATE_MANIFEST_FILENAME)
            || parts[0].eq_ignore_ascii_case("manifest.json")
            || parts[0].eq_ignore_ascii_case(STAGING_OWNERSHIP_MARKER_FILENAME))
    {
        bail!(
            "candidate path {} cannot target staging manifest or ownership marker",
            rel_path.display()
        );
    }
    if parts
        .iter()
        .any(|p| p.starts_with(TEMP_FILE_PREFIX) || p.starts_with(ASSEMBLE_PREFIX))
    {
        bail!(
            "candidate path {} cannot target internal temporary staging files",
            rel_path.display()
        );
    }

    Ok(parts.join("/").to_ascii_lowercase())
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

fn collect_source_blocking_reasons(
    receipts: &[SourceRunReceipt],
    blocking_reasons: &mut Vec<String>,
) {
    if receipts.is_empty() {
        blocking_reasons.push("no source run receipts recorded".to_string());
        return;
    }

    for receipt in receipts {
        let non_clean_outcome = match receipt.outcome {
            SourceOutcome::Complete | SourceOutcome::NoDiscovery => None,
            other => Some(other),
        };

        if let Some(outcome) = non_clean_outcome {
            let detail = receipt
                .error
                .as_deref()
                .map(|err| format!(": {err}"))
                .unwrap_or_default();
            blocking_reasons.push(format!(
                "source '{}' ({}) ended with outcome '{}'{}",
                receipt.source_id, receipt.provider_id, outcome, detail
            ));
        } else if let Some(err) = receipt.error.as_deref() {
            blocking_reasons.push(format!(
                "source '{}' ({}) reported error despite outcome '{}': {}",
                receipt.source_id, receipt.provider_id, receipt.outcome, err
            ));
        }
    }
}

fn collect_validation_blocking_reasons(
    report: &CatalogValidationReport,
    blocking_reasons: &mut Vec<String>,
) {
    if report.valid && report.errors.is_empty() {
        return;
    }

    if report.errors.is_empty() {
        blocking_reasons.push("catalog validation reported invalid tree".to_string());
        return;
    }

    blocking_reasons.push(format!(
        "catalog validation failed with {} error(s)",
        report.errors.len()
    ));
    for err in report.errors.iter().take(MAX_REPORTED_VALIDATION_ERRORS) {
        blocking_reasons.push(format!("validation error: {err}"));
    }
    if report.errors.len() > MAX_REPORTED_VALIDATION_ERRORS {
        blocking_reasons.push(format!(
            "... and {} additional validation error(s)",
            report.errors.len() - MAX_REPORTED_VALIDATION_ERRORS
        ));
    }
}

fn classify_run_outcome(
    manifest_complete: bool,
    receipts: &[SourceRunReceipt],
    verified_candidates: usize,
) -> RunOutcomeKind {
    if receipts.is_empty() {
        return if manifest_complete {
            if verified_candidates > 0 {
                RunOutcomeKind::Candidates
            } else {
                RunOutcomeKind::NotRun
            }
        } else if verified_candidates > 0 {
            RunOutcomeKind::Partial
        } else {
            RunOutcomeKind::NotRun
        };
    }

    let all_not_run = receipts.iter().all(|r| r.outcome == SourceOutcome::NotRun);
    let all_unsupported = receipts
        .iter()
        .all(|r| r.outcome == SourceOutcome::Unsupported);
    let all_blocked = receipts.iter().all(|r| r.outcome == SourceOutcome::Blocked);

    let any_complete = receipts
        .iter()
        .any(|r| r.outcome == SourceOutcome::Complete);
    let any_no_discovery = receipts
        .iter()
        .any(|r| r.outcome == SourceOutcome::NoDiscovery);
    let any_partial = receipts.iter().any(|r| r.outcome == SourceOutcome::Partial);
    let any_failed = receipts.iter().any(|r| r.outcome == SourceOutcome::Failed);
    let any_blocked = receipts.iter().any(|r| r.outcome == SourceOutcome::Blocked);
    let any_unsupported = receipts
        .iter()
        .any(|r| r.outcome == SourceOutcome::Unsupported);
    let any_not_run = receipts.iter().any(|r| r.outcome == SourceOutcome::NotRun);
    let any_unverified = receipts
        .iter()
        .any(|r| r.outcome == SourceOutcome::Unverified);

    if !manifest_complete {
        if verified_candidates > 0 || any_complete || any_partial || any_no_discovery {
            return RunOutcomeKind::Partial;
        }
        if all_not_run {
            return RunOutcomeKind::Cancelled;
        }
        if all_blocked {
            return RunOutcomeKind::Blocked;
        }
        if all_unsupported {
            return RunOutcomeKind::Unsupported;
        }
        return RunOutcomeKind::Failed;
    }

    if all_not_run {
        return RunOutcomeKind::NotRun;
    }
    if all_unsupported {
        return RunOutcomeKind::Unsupported;
    }
    if all_blocked {
        return RunOutcomeKind::Blocked;
    }

    let has_non_clean = any_failed
        || any_blocked
        || any_partial
        || any_unsupported
        || any_not_run
        || any_unverified;
    if has_non_clean {
        // `NotRun` alone is not cancellation: a source also ends that way when a budget runs out.
        if any_not_run
            && !any_failed
            && !any_blocked
            && !any_unsupported
            && !any_unverified
            && !any_partial
            && receipts.iter().any(|r| {
                r.fetches
                    .iter()
                    .any(|f| f.outcome == FetchOutcome::Cancelled)
            })
        {
            return RunOutcomeKind::Cancelled;
        }
        if verified_candidates > 0 || any_complete || any_partial || any_no_discovery {
            return RunOutcomeKind::Partial;
        }
        return RunOutcomeKind::Failed;
    }

    if verified_candidates > 0 {
        RunOutcomeKind::Candidates
    } else if any_complete {
        RunOutcomeKind::NoChange
    } else {
        RunOutcomeKind::NoDiscovery
    }
}

fn inspect_run_directory(
    run_dir_name: String,
    run_dir: PathBuf,
    catalog_root: &Path,
) -> StagingRunInspection {
    let staging = match StagingRoot::open_existing_run(&run_dir, catalog_root) {
        Ok(staging) => staging,
        Err(err) => {
            return StagingRunInspection {
                run_dir_name,
                run_dir,
                isolated_from_catalog: false,
                manifest_present: false,
                manifest_complete: false,
                staged_file_count: 0,
                has_temp_artifacts: false,
                incomplete: true,
                inspection_error: Some(err.to_string()),
            };
        }
    };

    let mut manifest_file_name: Option<String> = None;
    let mut has_temp_artifacts = false;
    let mut staged_file_count = 0usize;
    let mut inspection_error = None;

    for entry in WalkDir::new(staging.root()).follow_links(false) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                inspection_error = Some(format!("walking staging run: {err}"));
                break;
            }
        };
        if entry.depth() == 0 || !entry.file_type().is_file() {
            continue;
        }
        let rel = match entry.path().strip_prefix(staging.root()) {
            Ok(rel) => rel,
            Err(err) => {
                inspection_error = Some(format!("computing relative staging path: {err}"));
                break;
            }
        };
        let file_name = entry.file_name().to_string_lossy();
        if entry.depth() == 1
            && (file_name == CANDIDATE_MANIFEST_FILENAME || file_name == "manifest.json")
        {
            manifest_file_name = Some(file_name.into_owned());
        } else if entry.depth() == 1 && file_name == STAGING_OWNERSHIP_MARKER_FILENAME {
            continue;
        } else if file_name.starts_with(TEMP_FILE_PREFIX)
            || rel.components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .starts_with(TEMP_FILE_PREFIX)
            })
        {
            has_temp_artifacts = true;
        } else {
            staged_file_count += 1;
        }
    }

    let manifest_present = manifest_file_name.is_some();
    let manifest_complete = if let Some(ref name) = manifest_file_name {
        let manifest_path = staging.root().join(name);
        match std::fs::read(&manifest_path) {
            Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
                Ok(val) => is_manifest_json_complete(&val),
                Err(err) => {
                    inspection_error = Some(format!("invalid {name}: {err}"));
                    false
                }
            },
            Err(err) => {
                inspection_error = Some(format!("reading {name}: {err}"));
                false
            }
        }
    } else {
        false
    };

    let incomplete =
        !manifest_present || !manifest_complete || has_temp_artifacts || inspection_error.is_some();

    StagingRunInspection {
        run_dir_name,
        run_dir,
        isolated_from_catalog: true,
        manifest_present,
        manifest_complete,
        staged_file_count,
        has_temp_artifacts,
        incomplete,
        inspection_error,
    }
}

fn is_manifest_json_complete(val: &serde_json::Value) -> bool {
    for key in ["complete", "manifest_complete", "is_complete"] {
        if let Some(flag) = val.get(key).and_then(|v| v.as_bool()) {
            return flag;
        }
    }
    val.get("completed_at")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty())
}

fn is_same_or_inside_catalog(candidate: &Path, catalog_root: &Path) -> Result<bool> {
    let Ok(canon_catalog) = std::fs::canonicalize(catalog_root) else {
        return Ok(false);
    };
    let canon_candidate = std::fs::canonicalize(candidate)
        .with_context(|| format!("canonicalizing {}", candidate.display()))?;
    Ok(canon_candidate.starts_with(&canon_catalog))
}

fn is_same_path(a: &Path, b: &Path) -> Result<bool> {
    let Ok(canon_b) = std::fs::canonicalize(b) else {
        return Ok(false);
    };
    let canon_a =
        std::fs::canonicalize(a).with_context(|| format!("canonicalizing {}", a.display()))?;
    Ok(canon_a == canon_b)
}

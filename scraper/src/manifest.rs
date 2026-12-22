//! Base-catalog pinning, versioned candidate manifest, and pre-publication reconciliation (BE-22).
//!
//! This module guarantees fail-closed provenance between a scraper staging run and the catalog
//! base commit/snapshot it was derived from:
//! - `BaseIdentity` verifies git commit SHA and working-tree cleanliness directly via `git` on
//!   `catalog_root` (never trusting caller-supplied git strings) alongside a deterministic
//!   `CatalogSnapshotDigest` across `providers/`, `models/`, and `aliases.yaml`.
//! - `CandidateManifest` transitions explicitly from `manifest_complete: false` (via
//!   `write_incomplete`) to `manifest_complete: true` (via `finalize_atomic`) only after every
//!   staged file under `staging_root` is digested, accounted for, and free of path/case collisions
//!   or unexpected files.
//! - `reconcile_manifest_against_base` re-captures the current catalog base and fails closed if
//!   the snapshot or git state advanced, if `CreateNewModel` targets already exist, if canonical
//!   model IDs collide across providers, or if staged disk contents diverge from the manifest.

use crate::staging_fs::{
    CatalogFileDigest, CatalogSnapshotDigest, STAGING_OWNERSHIP_MARKER_FILENAME, StagingRoot,
    compute_catalog_digest, reject_symlink_or_reparse_meta, reject_symlinks_and_reparse_points,
    sha256_hex, validate_catalog_identifier, validate_relative_candidate_path,
    write_atomic_replace,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

/// Current schema version for serialized [`CandidateManifest`] artifacts.
pub const CANDIDATE_MANIFEST_SCHEMA_VERSION: u8 = 1;

/// Default filename for a staged candidate manifest inside [`StagingRoot::root`].
pub const CANDIDATE_MANIFEST_FILENAME: &str = "candidate-manifest.json";

const INCOMPLETE_ELIGIBILITY_REASON: &str = "manifest is incomplete";
const MAX_FILENAME_BYTES: usize = 255;

/// Verified identity of the catalog base against which a staging run was executed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseIdentity {
    pub git_commit_sha: Option<String>,
    pub git_clean: Option<bool>,
    pub git_lineage_verified: bool,
    pub snapshot_digest: CatalogSnapshotDigest,
    pub requested_provider_selector: String,
    pub effective_provider_scope: Vec<String>,
    pub run_id: String,
    pub receipt_schema_version: u8,
}

/// Operation classification for a single candidate entry in [`CandidateManifest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateOperationType {
    CreateNewModel,
    ProposedUpdateReviewOnly,
    ProposedAliasReviewOnly,
}

/// Explicit fail-closed eligibility status of a candidate manifest for human review / publication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicationEligibility {
    EligibleForCandidateReview,
    Ineligible { reasons: Vec<String> },
}

impl PublicationEligibility {
    /// Returns `true` only when the manifest is explicitly eligible for candidate review.
    pub const fn is_eligible(&self) -> bool {
        matches!(self, Self::EligibleForCandidateReview)
    }
}

/// Single staged candidate artifact tracked by [`CandidateManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateManifestEntry {
    pub relative_path: String,
    pub provider: String,
    pub model_id: String,
    pub sha256: String,
    pub byte_len: u64,
    pub operation_type: CandidateOperationType,
    pub review_entry_ids: Vec<String>,
    pub source_receipt_refs: Vec<String>,
}

/// Versioned manifest binding staged candidate files to a pinned [`BaseIdentity`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateManifest {
    pub schema_version: u8,
    pub run_id: String,
    pub base_identity: BaseIdentity,
    pub provider_scope: Vec<String>,
    pub candidates: Vec<CandidateManifestEntry>,
    pub validation_passed: Option<bool>,
    pub validation_errors: Vec<String>,
    pub manifest_complete: bool,
    pub publication_eligibility: PublicationEligibility,
    pub failure_reasons: Vec<String>,
}

/// Result of reconciling a finalized [`CandidateManifest`] and [`StagingRoot`] against the
/// current catalog root prior to candidate review or publication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseReconciliationReport {
    pub publication_eligible: bool,
    pub stale_base: bool,
    pub stale_reasons: Vec<String>,
    pub collisions: Vec<String>,
    pub duplicate_model_ids: Vec<String>,
    pub disk_mismatches: Vec<String>,
    pub errors: Vec<String>,
    pub expected_base: BaseIdentity,
    pub current_base: BaseIdentity,
}

/// Captures a verified [`BaseIdentity`] for `catalog_root`.
///
/// Git commit SHA and working-tree cleanliness are inspected directly on `catalog_root` via
/// `git rev-parse HEAD` and `git status --porcelain`; non-git or dirty working trees never
/// receive `git_lineage_verified = true` and record `git_clean = Some(false)` when dirty or
/// non-git.
pub fn capture_base_identity(
    catalog_root: &Path,
    requested_provider: &str,
    effective_scope: Vec<String>,
    run_id: &str,
    receipt_schema_version: u8,
) -> Result<BaseIdentity> {
    ensure!(
        !requested_provider.trim().is_empty(),
        "requested_provider_selector must not be empty"
    );
    ensure!(!run_id.trim().is_empty(), "run_id must not be empty");

    let snapshot_digest = compute_catalog_digest(catalog_root).with_context(|| {
        format!(
            "computing catalog snapshot digest at {}",
            catalog_root.display()
        )
    })?;
    let (git_commit_sha, git_clean) = inspect_git_state(catalog_root)?;
    let git_lineage_verified = git_commit_sha.is_some() && git_clean == Some(true);

    Ok(BaseIdentity {
        git_commit_sha,
        git_clean,
        git_lineage_verified,
        snapshot_digest,
        requested_provider_selector: requested_provider.to_string(),
        effective_provider_scope: effective_scope,
        run_id: run_id.to_string(),
        receipt_schema_version,
    })
}

impl CandidateManifest {
    /// Creates a new incomplete manifest pinned to `base_identity` and marked `Ineligible` until
    /// all staged artifacts are written, digested, validated, and atomically finalized.
    pub fn new_incomplete(
        run_id: impl Into<String>,
        base_identity: BaseIdentity,
        provider_scope: Vec<String>,
    ) -> Self {
        Self {
            schema_version: CANDIDATE_MANIFEST_SCHEMA_VERSION,
            run_id: run_id.into(),
            base_identity,
            provider_scope,
            candidates: Vec::new(),
            validation_passed: None,
            validation_errors: Vec::new(),
            manifest_complete: false,
            publication_eligibility: PublicationEligibility::Ineligible {
                reasons: vec![INCOMPLETE_ELIGIBILITY_REASON.to_string()],
            },
            failure_reasons: Vec::new(),
        }
    }

    /// Atomically writes an incomplete manifest (`manifest_complete: false`) to
    /// `staging_root.root().join(CANDIDATE_MANIFEST_FILENAME)`.
    pub fn write_incomplete(&mut self, staging_root: &StagingRoot) -> Result<PathBuf> {
        self.write_incomplete_named(staging_root, CANDIDATE_MANIFEST_FILENAME)
    }

    /// Atomically writes an incomplete manifest (`manifest_complete: false`) to
    /// `staging_root.root().join(filename)`.
    pub fn write_incomplete_named(
        &mut self,
        staging_root: &StagingRoot,
        filename: &str,
    ) -> Result<PathBuf> {
        validate_manifest_filename(filename)?;
        self.manifest_complete = false;
        if self.publication_eligibility.is_eligible() {
            self.publication_eligibility = PublicationEligibility::Ineligible {
                reasons: vec![INCOMPLETE_ELIGIBILITY_REASON.to_string()],
            };
        }

        let bytes =
            serde_json::to_vec_pretty(self).context("serializing incomplete candidate manifest")?;
        write_atomic_replace(staging_root.root(), filename, &bytes)
            .with_context(|| format!("writing incomplete manifest {filename}"))
    }

    /// Verifies every staged artifact and manifest invariant, then atomically writes the
    /// finalized manifest (`manifest_complete: true`) to `CANDIDATE_MANIFEST_FILENAME`.
    ///
    /// On any verification or write failure, `self.manifest_complete` remains `false` and the
    /// manifest on disk is never overwritten with `manifest_complete: true`.
    pub fn finalize_atomic(&mut self, staging_root: &StagingRoot) -> Result<PathBuf> {
        self.finalize_atomic_named(staging_root, CANDIDATE_MANIFEST_FILENAME)
    }

    /// Verifies every staged artifact and manifest invariant, then atomically writes the
    /// finalized manifest (`manifest_complete: true`) to `staging_root.root().join(filename)`.
    pub fn finalize_atomic_named(
        &mut self,
        staging_root: &StagingRoot,
        filename: &str,
    ) -> Result<PathBuf> {
        self.manifest_complete = false;
        validate_manifest_filename(filename)?;
        validate_manifest_header(self)?;

        let disk_errors =
            verify_manifest_against_staging_collect(self, Some(filename), staging_root)?;
        if !disk_errors.is_empty() {
            bail!(
                "refusing to finalize candidate manifest against staging {}: {}",
                staging_root.root().display(),
                disk_errors.join("; ")
            );
        }

        let finalized_eligibility = normalize_final_eligibility(self);
        let mut payload = self.clone();
        payload.manifest_complete = true;
        payload.publication_eligibility = finalized_eligibility.clone();

        let bytes = serde_json::to_vec_pretty(&payload)
            .context("serializing finalized candidate manifest")?;
        let path = write_atomic_replace(staging_root.root(), filename, &bytes)
            .with_context(|| format!("atomically finalizing manifest {filename}"))?;

        self.manifest_complete = true;
        self.publication_eligibility = finalized_eligibility;
        Ok(path)
    }

    /// Loads a manifest from `manifest_path` and strictly verifies it against `staging_root`.
    ///
    /// Fails if `manifest_path` or `staging_root` contains symlinks/reparse points, if
    /// `manifest_complete` is `false`, if any staged file under `models/` (or elsewhere in
    /// `staging_root`) is missing from `candidates`, if any manifest entry is missing on disk or
    /// has a mismatched `sha256` or `byte_len`, or if duplicate/case-colliding paths exist.
    pub fn load_and_verify_against_staging(
        manifest_path: &Path,
        staging_root: &StagingRoot,
    ) -> Result<CandidateManifest> {
        ensure!(
            !manifest_path.as_os_str().is_empty(),
            "manifest path must not be empty"
        );
        verify_staging_root_dir(staging_root)?;

        let manifest_meta = std::fs::symlink_metadata(manifest_path)
            .with_context(|| format!("inspecting manifest file {}", manifest_path.display()))?;
        reject_symlink_or_reparse_meta(manifest_path, &manifest_meta)?;
        ensure!(
            manifest_meta.file_type().is_file(),
            "manifest path {} is not a regular file",
            manifest_path.display()
        );
        if let Some(parent) = manifest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let parent_meta = std::fs::symlink_metadata(parent).with_context(|| {
                format!("inspecting manifest parent directory {}", parent.display())
            })?;
            reject_symlink_or_reparse_meta(parent, &parent_meta)?;
            ensure!(
                parent_meta.file_type().is_dir(),
                "manifest parent {} is not a directory",
                parent.display()
            );
        }

        let manifest_rel_in_staging = resolve_manifest_rel_in_staging(manifest_path, staging_root)?;
        if let Some(rel) = &manifest_rel_in_staging {
            reject_symlinks_and_reparse_points(staging_root.root(), Path::new(rel))?;
            ensure!(
                !rel.starts_with("models/"),
                "manifest path must not reside under models/: {}",
                rel
            );
        }

        let raw = std::fs::read(manifest_path)
            .with_context(|| format!("reading candidate manifest {}", manifest_path.display()))?;
        let manifest: CandidateManifest = serde_json::from_slice(&raw)
            .with_context(|| format!("parsing candidate manifest {}", manifest_path.display()))?;

        validate_manifest_header(&manifest)?;
        ensure!(
            manifest.manifest_complete,
            "candidate manifest {} is incomplete (manifest_complete == false); recorded reasons: [{}]",
            manifest_path.display(),
            manifest.failure_reasons.join("; ")
        );

        let disk_errors = verify_manifest_against_staging_collect(
            &manifest,
            manifest_rel_in_staging.as_deref(),
            staging_root,
        )?;
        if !disk_errors.is_empty() {
            bail!(
                "candidate manifest {} failed staging verification: {}",
                manifest_path.display(),
                disk_errors.join("; ")
            );
        }

        Ok(manifest)
    }
}

/// Reconciles `manifest` and its staged artifacts in `staging_root` against `current_catalog_root`.
///
/// Fails closed (`publication_eligible = false`) when the catalog snapshot or git HEAD has
/// advanced (`stale_base = true`), when `CreateNewModel` targets already exist in
/// `current_catalog_root`, when canonical model IDs collide across providers, when manifest/disk
/// mismatches exist, or when the manifest itself is incomplete or validation-ineligible.
pub fn reconcile_manifest_against_base(
    manifest: &CandidateManifest,
    staging_root: &StagingRoot,
    current_catalog_root: &Path,
) -> Result<BaseReconciliationReport> {
    verify_staging_root_dir(staging_root)?;

    let current_base = capture_base_identity(
        current_catalog_root,
        &manifest.base_identity.requested_provider_selector,
        manifest.base_identity.effective_provider_scope.clone(),
        &manifest.run_id,
        manifest.base_identity.receipt_schema_version,
    )
    .with_context(|| {
        format!(
            "re-capturing base identity for reconciliation at {}",
            current_catalog_root.display()
        )
    })?;

    let mut stale_reasons = Vec::new();
    let mut collisions = Vec::new();
    let mut duplicate_model_ids = Vec::new();
    let mut disk_mismatches = Vec::new();
    let mut errors = Vec::new();

    collect_manifest_precondition_errors(manifest, &mut errors);
    collect_base_staleness(&manifest.base_identity, &current_base, &mut stale_reasons);
    let stale_base = !stale_reasons.is_empty();
    errors.extend(stale_reasons.iter().cloned());

    let default_manifest_path = staging_root.root().join(CANDIDATE_MANIFEST_FILENAME);
    let manifest_on_disk_rel = match std::fs::symlink_metadata(&default_manifest_path) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(&default_manifest_path, &meta)?;
            ensure!(
                meta.file_type().is_file(),
                "staged manifest path {} is not a regular file",
                default_manifest_path.display()
            );
            let raw = std::fs::read(&default_manifest_path).with_context(|| {
                format!(
                    "reading staged manifest {} during reconciliation",
                    default_manifest_path.display()
                )
            })?;
            match serde_json::from_slice::<CandidateManifest>(&raw) {
                Ok(on_disk) => {
                    if &on_disk != manifest {
                        disk_mismatches.push(format!(
                            "on-disk manifest {} does not match in-memory manifest",
                            CANDIDATE_MANIFEST_FILENAME
                        ));
                    }
                }
                Err(err) => {
                    disk_mismatches.push(format!(
                        "failed to parse on-disk manifest {}: {err}",
                        CANDIDATE_MANIFEST_FILENAME
                    ));
                }
            }
            Some(CANDIDATE_MANIFEST_FILENAME)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "inspecting staged manifest {}",
                    default_manifest_path.display()
                )
            });
        }
    };

    let staging_issues =
        verify_manifest_against_staging_collect(manifest, manifest_on_disk_rel, staging_root)?;
    disk_mismatches.extend(staging_issues);
    errors.extend(disk_mismatches.iter().cloned());

    check_catalog_collisions_and_duplicates(
        manifest,
        &current_base,
        current_catalog_root,
        &mut collisions,
        &mut duplicate_model_ids,
        &mut errors,
    )?;

    let publication_eligible = !stale_base
        && collisions.is_empty()
        && duplicate_model_ids.is_empty()
        && disk_mismatches.is_empty()
        && errors.is_empty();

    Ok(BaseReconciliationReport {
        publication_eligible,
        stale_base,
        stale_reasons,
        collisions,
        duplicate_model_ids,
        disk_mismatches,
        errors,
        expected_base: manifest.base_identity.clone(),
        current_base,
    })
}

fn inspect_git_state(catalog_root: &Path) -> Result<(Option<String>, Option<bool>)> {
    let dot_git = catalog_root.join(".git");
    match std::fs::symlink_metadata(&dot_git) {
        Ok(meta) => reject_symlink_or_reparse_meta(&dot_git, &meta)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("inspecting {}", dot_git.display()));
        }
    }

    let inside = match Command::new("git")
        .arg("-C")
        .arg(catalog_root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
    {
        Ok(out) => out,
        Err(_) => return Ok((None, None)),
    };

    let inside_stdout = String::from_utf8_lossy(&inside.stdout);
    if !inside.status.success() || inside_stdout.trim() != "true" {
        return Ok((None, Some(false)));
    }

    let head_sha = match Command::new("git")
        .arg("-C")
        .arg(catalog_root)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
    {
        Ok(out) if out.status.success() => {
            let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if is_valid_git_sha(&trimmed) {
                Some(trimmed.to_ascii_lowercase())
            } else {
                None
            }
        }
        _ => None,
    };

    let git_clean = if head_sha.is_none() {
        Some(false)
    } else {
        match Command::new("git")
            .arg("-C")
            .arg(catalog_root)
            .args(["status", "--porcelain"])
            .output()
        {
            Ok(out) if out.status.success() => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                Some(stdout.trim().is_empty())
            }
            _ => None,
        }
    };

    Ok((head_sha, git_clean))
}

fn is_valid_git_sha(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_manifest_header(manifest: &CandidateManifest) -> Result<()> {
    ensure!(
        manifest.schema_version == CANDIDATE_MANIFEST_SCHEMA_VERSION,
        "unsupported candidate manifest schema_version: {} (expected {})",
        manifest.schema_version,
        CANDIDATE_MANIFEST_SCHEMA_VERSION
    );
    ensure!(
        !manifest.run_id.trim().is_empty(),
        "candidate manifest run_id must not be empty"
    );
    ensure!(
        manifest.run_id == manifest.base_identity.run_id,
        "candidate manifest run_id '{}' does not match base_identity.run_id '{}'",
        manifest.run_id,
        manifest.base_identity.run_id
    );
    Ok(())
}

fn normalize_final_eligibility(manifest: &CandidateManifest) -> PublicationEligibility {
    let mut reasons = Vec::new();
    if manifest.validation_passed != Some(true) {
        reasons.push(match manifest.validation_passed {
            Some(false) => "catalog validation failed".to_string(),
            None => "catalog validation has not passed (validation_passed is null)".to_string(),
            Some(true) => unreachable!(),
        });
    }
    for err in &manifest.validation_errors {
        reasons.push(format!("validation error: {err}"));
    }
    for reason in &manifest.failure_reasons {
        reasons.push(format!("failure: {reason}"));
    }

    if reasons.is_empty() {
        match &manifest.publication_eligibility {
            PublicationEligibility::EligibleForCandidateReview => {
                PublicationEligibility::EligibleForCandidateReview
            }
            PublicationEligibility::Ineligible {
                reasons: existing_reasons,
            } => {
                let remaining: Vec<String> = existing_reasons
                    .iter()
                    .filter(|r| r.as_str() != INCOMPLETE_ELIGIBILITY_REASON)
                    .cloned()
                    .collect();
                if remaining.is_empty() {
                    PublicationEligibility::EligibleForCandidateReview
                } else {
                    PublicationEligibility::Ineligible { reasons: remaining }
                }
            }
        }
    } else {
        if let PublicationEligibility::Ineligible {
            reasons: existing_reasons,
        } = &manifest.publication_eligibility
        {
            for r in existing_reasons {
                if r != INCOMPLETE_ELIGIBILITY_REASON && !reasons.contains(r) {
                    reasons.push(r.clone());
                }
            }
        }
        PublicationEligibility::Ineligible { reasons }
    }
}

fn collect_manifest_precondition_errors(manifest: &CandidateManifest, errors: &mut Vec<String>) {
    if manifest.schema_version != CANDIDATE_MANIFEST_SCHEMA_VERSION {
        errors.push(format!(
            "unsupported manifest schema_version {} (expected {})",
            manifest.schema_version, CANDIDATE_MANIFEST_SCHEMA_VERSION
        ));
    }
    if !manifest.manifest_complete {
        errors.push("manifest is incomplete (manifest_complete == false)".to_string());
    }
    if manifest.run_id.trim().is_empty() {
        errors.push("manifest run_id is empty".to_string());
    } else if manifest.run_id != manifest.base_identity.run_id {
        errors.push(format!(
            "manifest run_id '{}' does not match base_identity.run_id '{}'",
            manifest.run_id, manifest.base_identity.run_id
        ));
    }
    if manifest.validation_passed != Some(true) {
        errors.push(match manifest.validation_passed {
            Some(false) => "manifest validation_passed is false".to_string(),
            None => "manifest validation_passed is null".to_string(),
            Some(true) => unreachable!(),
        });
    }
    for err in &manifest.validation_errors {
        errors.push(format!("manifest validation error: {err}"));
    }
    for reason in &manifest.failure_reasons {
        errors.push(format!("manifest failure reason: {reason}"));
    }
    if let PublicationEligibility::Ineligible { reasons } = &manifest.publication_eligibility {
        if reasons.is_empty() {
            errors.push("manifest publication_eligibility is ineligible".to_string());
        } else {
            for r in reasons {
                errors.push(format!("manifest ineligible: {r}"));
            }
        }
    }
}

fn collect_base_staleness(
    expected: &BaseIdentity,
    current: &BaseIdentity,
    stale_reasons: &mut Vec<String>,
) {
    if expected.git_commit_sha != current.git_commit_sha {
        stale_reasons.push(format!(
            "git HEAD commit changed from {:?} to {:?}",
            expected.git_commit_sha, current.git_commit_sha
        ));
    }
    if expected.git_lineage_verified && !current.git_lineage_verified {
        stale_reasons.push("catalog git lineage is no longer clean/verified".to_string());
    } else if !expected.git_lineage_verified && current.git_lineage_verified {
        stale_reasons.push("catalog git lineage changed from unverified to verified".to_string());
    }

    if expected.snapshot_digest.sha256 != current.snapshot_digest.sha256
        || expected.snapshot_digest.file_count != current.snapshot_digest.file_count
        || expected.snapshot_digest.files != current.snapshot_digest.files
    {
        let diff_summary =
            summarize_snapshot_diff(&expected.snapshot_digest, &current.snapshot_digest);
        stale_reasons.push(format!(
            "catalog snapshot digest changed (expected {}, current {}){}",
            expected.snapshot_digest.sha256, current.snapshot_digest.sha256, diff_summary
        ));
    }
}

fn summarize_snapshot_diff(
    expected: &CatalogSnapshotDigest,
    current: &CatalogSnapshotDigest,
) -> String {
    let expected_map: BTreeMap<&str, &CatalogFileDigest> = expected
        .files
        .iter()
        .map(|f| (f.relative_path.as_str(), f))
        .collect();
    let current_map: BTreeMap<&str, &CatalogFileDigest> = current
        .files
        .iter()
        .map(|f| (f.relative_path.as_str(), f))
        .collect();

    let mut changed = Vec::new();
    for (path, cur) in &current_map {
        match expected_map.get(path) {
            None => changed.push(format!("added:{path}")),
            Some(exp) if *exp != *cur => changed.push(format!("modified:{path}")),
            Some(_) => {}
        }
    }
    for path in expected_map.keys() {
        if !current_map.contains_key(path) {
            changed.push(format!("removed:{path}"));
        }
    }

    if changed.is_empty() {
        String::new()
    } else {
        let preview: Vec<_> = changed.iter().take(5).cloned().collect();
        let extra = changed.len().saturating_sub(preview.len());
        if extra > 0 {
            format!(" [changes: {}, +{extra} more]", preview.join(", "))
        } else {
            format!(" [changes: {}]", preview.join(", "))
        }
    }
}

fn verify_manifest_against_staging_collect(
    manifest: &CandidateManifest,
    excluded_manifest_rel: Option<&str>,
    staging_root: &StagingRoot,
) -> Result<Vec<String>> {
    verify_staging_root_dir(staging_root)?;

    let mut errors = Vec::new();
    let mut disk_files: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut disk_lower_to_exact: HashMap<String, String> = HashMap::new();

    for entry in WalkDir::new(staging_root.root()).follow_links(false) {
        let entry = entry.with_context(|| {
            format!(
                "walking staging directory {}",
                staging_root.root().display()
            )
        })?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(path)
            .with_context(|| format!("inspecting staging entry {}", path.display()))?;
        reject_symlink_or_reparse_meta(path, &meta)?;

        if entry.depth() == 0 || meta.file_type().is_dir() {
            continue;
        }
        ensure!(
            meta.file_type().is_file(),
            "unexpected non-regular entry in staging directory: {}",
            path.display()
        );

        let rel = path.strip_prefix(staging_root.root()).with_context(|| {
            format!(
                "computing relative path for {} under {}",
                path.display(),
                staging_root.root().display()
            )
        })?;
        let rel_str = forward_slash_relative_path(rel)?;
        let lower_key = rel_str.to_ascii_lowercase();

        if let Some(prev) = disk_lower_to_exact.insert(lower_key.clone(), rel_str.clone()) {
            errors.push(format!(
                "case-insensitive path collision on disk in staging: '{prev}' vs '{rel_str}'"
            ));
            continue;
        }

        if rel_str == STAGING_OWNERSHIP_MARKER_FILENAME {
            continue;
        }
        if STAGING_OWNERSHIP_MARKER_FILENAME.eq_ignore_ascii_case(&rel_str) {
            errors.push(format!(
                "case-colliding staging ownership marker artifact in staging: '{rel_str}'"
            ));
            continue;
        }

        if let Some(manifest_rel) = excluded_manifest_rel {
            if rel_str == manifest_rel {
                continue;
            }
            if manifest_rel.eq_ignore_ascii_case(&rel_str) {
                errors.push(format!(
                    "case-colliding manifest artifact in staging: '{rel_str}'"
                ));
                continue;
            }
        }

        disk_files.insert(rel_str, path.to_path_buf());
    }

    let mut seen_entry_paths: HashSet<String> = HashSet::new();
    let mut seen_entry_lower_paths: HashMap<String, String> = HashMap::new();
    let mut matched_disk_paths: HashSet<String> = HashSet::new();

    for (idx, entry) in manifest.candidates.iter().enumerate() {
        if let Err(err) = validate_candidate_entry_fields(entry, excluded_manifest_rel) {
            errors.push(format!("candidates[{idx}]: {err}"));
            continue;
        }

        if !seen_entry_paths.insert(entry.relative_path.clone()) {
            errors.push(format!(
                "duplicate candidate relative_path in manifest: '{}'",
                entry.relative_path
            ));
            continue;
        }

        let lower_rel = entry.relative_path.to_ascii_lowercase();
        if let Some(prev) = seen_entry_lower_paths.insert(lower_rel, entry.relative_path.clone()) {
            errors.push(format!(
                "case-colliding candidate relative_path in manifest: '{prev}' vs '{}'",
                entry.relative_path
            ));
            continue;
        }

        match disk_files.get(&entry.relative_path) {
            None => {
                errors.push(format!(
                    "manifest entry '{}' is missing on staging disk",
                    entry.relative_path
                ));
            }
            Some(full_path) => {
                matched_disk_paths.insert(entry.relative_path.clone());
                let bytes = std::fs::read(full_path).with_context(|| {
                    format!("reading staged candidate file {}", full_path.display())
                })?;
                let actual_len = bytes.len() as u64;
                if actual_len != entry.byte_len {
                    errors.push(format!(
                        "byte_len mismatch for '{}': manifest={} disk={}",
                        entry.relative_path, entry.byte_len, actual_len
                    ));
                }
                let actual_sha = sha256_hex(&bytes);
                if actual_sha != entry.sha256 {
                    errors.push(format!(
                        "sha256 mismatch for '{}': manifest={} disk={}",
                        entry.relative_path, entry.sha256, actual_sha
                    ));
                }
            }
        }
    }

    for rel_path in disk_files.keys() {
        if !matched_disk_paths.contains(rel_path) {
            if rel_path.starts_with("models/") {
                errors.push(format!(
                    "unexpected staged file under models/ not present in manifest candidates: '{rel_path}'"
                ));
            } else {
                errors.push(format!(
                    "unexpected file in staging directory not present in manifest candidates: '{rel_path}'"
                ));
            }
        }
    }

    Ok(errors)
}

fn validate_candidate_entry_fields(
    entry: &CandidateManifestEntry,
    excluded_manifest_rel: Option<&str>,
) -> Result<()> {
    validate_catalog_identifier(&entry.provider).context("invalid provider identifier")?;
    validate_catalog_identifier(&entry.model_id).context("invalid model_id identifier")?;

    ensure!(
        !entry.relative_path.is_empty() && !entry.relative_path.contains('\\'),
        "relative_path '{}' must be non-empty and use forward slashes",
        entry.relative_path
    );
    let rel = Path::new(&entry.relative_path);
    validate_relative_normal_path(rel)?;
    let normalized = forward_slash_relative_path(rel)?;
    ensure!(
        normalized == entry.relative_path,
        "relative_path '{}' is not canonically normalized ('{}')",
        entry.relative_path,
        normalized
    );

    ensure!(
        !entry
            .relative_path
            .eq_ignore_ascii_case(STAGING_OWNERSHIP_MARKER_FILENAME),
        "candidate relative_path '{}' collides with staging ownership marker",
        entry.relative_path
    );

    if let Some(manifest_rel) = excluded_manifest_rel {
        ensure!(
            !entry.relative_path.eq_ignore_ascii_case(manifest_rel),
            "candidate relative_path '{}' collides with manifest file",
            entry.relative_path
        );
    }

    if entry.operation_type == CandidateOperationType::CreateNewModel
        || entry.relative_path.starts_with("models/")
    {
        let expected_rel = validate_relative_candidate_path(&entry.provider, &entry.model_id)?;
        let expected_str = forward_slash_relative_path(&expected_rel)?;
        ensure!(
            entry.relative_path == expected_str,
            "relative_path '{}' must equal canonical path '{}'",
            entry.relative_path,
            expected_str
        );
    }

    ensure!(
        is_valid_sha256_lower_hex(&entry.sha256),
        "invalid sha256 digest '{}' for '{}'",
        entry.sha256,
        entry.relative_path
    );

    Ok(())
}

fn check_catalog_collisions_and_duplicates(
    manifest: &CandidateManifest,
    current_base: &BaseIdentity,
    current_catalog_root: &Path,
    collisions: &mut Vec<String>,
    duplicate_model_ids: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> Result<()> {
    let mut catalog_lower_paths: HashSet<String> = HashSet::new();
    let mut catalog_models_by_lower_id: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

    for file in &current_base.snapshot_digest.files {
        catalog_lower_paths.insert(file.relative_path.to_ascii_lowercase());
        if let Some((provider, model_id)) = parse_catalog_model_rel_path(&file.relative_path) {
            catalog_models_by_lower_id
                .entry(model_id.to_ascii_lowercase())
                .or_default()
                .push((provider.to_string(), file.relative_path.clone()));
        }
    }

    let mut manifest_models_by_lower_id: BTreeMap<String, BTreeSet<(String, String)>> =
        BTreeMap::new();

    for entry in &manifest.candidates {
        if let Err(err) = validate_candidate_entry_fields(entry, None) {
            errors.push(format!(
                "invalid candidate entry '{}': {err}",
                entry.relative_path
            ));
            continue;
        }

        if entry.operation_type == CandidateOperationType::CreateNewModel {
            let rel = Path::new(&entry.relative_path);
            reject_symlinks_and_reparse_points(current_catalog_root, rel)?;
            let target = current_catalog_root.join(rel);
            match std::fs::symlink_metadata(&target) {
                Ok(meta) => {
                    reject_symlink_or_reparse_meta(&target, &meta)?;
                    let msg = format!(
                        "existing-file collision for create_new_model: '{}' already exists in catalog",
                        entry.relative_path
                    );
                    collisions.push(msg.clone());
                    errors.push(msg);
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    if catalog_lower_paths.contains(&entry.relative_path.to_ascii_lowercase()) {
                        let msg = format!(
                            "case-insensitive file collision for create_new_model: '{}' collides with existing catalog entry",
                            entry.relative_path
                        );
                        collisions.push(msg.clone());
                        errors.push(msg);
                    }
                }
                Err(err) => {
                    return Err(err).with_context(|| {
                        format!("inspecting catalog target {}", target.display())
                    });
                }
            }
        }

        if matches!(
            entry.operation_type,
            CandidateOperationType::CreateNewModel
                | CandidateOperationType::ProposedUpdateReviewOnly
        ) {
            let lower_id = entry.model_id.to_ascii_lowercase();
            if let Some(existing_entries) = catalog_models_by_lower_id.get(&lower_id) {
                for (existing_provider, existing_path) in existing_entries {
                    if !existing_provider.eq_ignore_ascii_case(&entry.provider) {
                        let msg = format!(
                            "duplicate canonical model id '{}' across providers: candidate provider '{}' vs existing catalog entry '{}' ({})",
                            entry.model_id, entry.provider, existing_provider, existing_path
                        );
                        if !duplicate_model_ids.contains(&msg) {
                            duplicate_model_ids.push(msg.clone());
                            collisions.push(msg.clone());
                            errors.push(msg);
                        }
                    }
                }
            }

            manifest_models_by_lower_id
                .entry(lower_id)
                .or_default()
                .insert((entry.provider.clone(), entry.relative_path.clone()));
        }
    }

    for (lower_id, occurrences) in manifest_models_by_lower_id {
        let providers: BTreeSet<String> = occurrences
            .iter()
            .map(|(provider, _)| provider.to_ascii_lowercase())
            .collect();
        if providers.len() > 1 {
            let formatted: Vec<String> = occurrences
                .iter()
                .map(|(p, path)| format!("{p} ({path})"))
                .collect();
            let msg = format!(
                "duplicate canonical model id '{}' across providers in manifest: {}",
                lower_id,
                formatted.join(", ")
            );
            duplicate_model_ids.push(msg.clone());
            collisions.push(msg.clone());
            errors.push(msg);
        }
    }

    Ok(())
}

fn parse_catalog_model_rel_path(rel_path: &str) -> Option<(&str, &str)> {
    let rest = rel_path.strip_prefix("models/")?;
    let mut parts = rest.split('/');
    let provider = parts.next()?;
    let filename = parts.next()?;
    if parts.next().is_some() || provider.is_empty() {
        return None;
    }
    let model_id = filename.strip_suffix(".yaml")?;
    if model_id.is_empty() {
        return None;
    }
    Some((provider, model_id))
}

fn resolve_manifest_rel_in_staging(
    manifest_path: &Path,
    staging_root: &StagingRoot,
) -> Result<Option<String>> {
    let canon_staging = std::fs::canonicalize(staging_root.root()).with_context(|| {
        format!(
            "canonicalizing staging root {}",
            staging_root.root().display()
        )
    })?;
    let canon_manifest = std::fs::canonicalize(manifest_path)
        .with_context(|| format!("canonicalizing manifest path {}", manifest_path.display()))?;

    match canon_manifest.strip_prefix(&canon_staging) {
        Ok(rel) => Ok(Some(forward_slash_relative_path(rel)?)),
        Err(_) => Ok(None),
    }
}

fn verify_staging_root_dir(staging_root: &StagingRoot) -> Result<()> {
    let root = staging_root.root();
    let meta = std::fs::symlink_metadata(root)
        .with_context(|| format!("inspecting staging root {}", root.display()))?;
    reject_symlink_or_reparse_meta(root, &meta)?;
    ensure!(
        meta.file_type().is_dir(),
        "staging root {} is not a directory",
        root.display()
    );
    Ok(())
}

fn validate_manifest_filename(filename: &str) -> Result<()> {
    validate_single_filename_component(filename)?;
    ensure!(
        filename != "models",
        "manifest filename must not be 'models'"
    );
    ensure!(
        !filename.eq_ignore_ascii_case(STAGING_OWNERSHIP_MARKER_FILENAME),
        "manifest filename must not collide with staging ownership marker"
    );
    ensure!(
        !filename.starts_with(".almanac-tmp."),
        "manifest filename must not use internal temp file prefix"
    );
    Ok(())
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

fn is_valid_sha256_lower_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

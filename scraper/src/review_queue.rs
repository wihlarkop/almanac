//! BE-19 (#74) review queue, conflict/unverified classification, and deterministic
//! review reporting.
//!
//! This module classifies candidate catalog changes, pricing drift, lifecycle
//! transitions, stale/blocked/unsupported sources, and multi-source conflicts
//! into an auditable review queue. It enforces fail-closed review policies:
//! - Lifecycle changes, aliases, new providers, pricing drift, and conflicts are
//!   never eligible for auto-acceptance.
//! - Quality metrics (`precision`, `recall`, `freshness`) are explicitly marked
//!   `Unavailable` unless backed by an independently verified baseline; hit counts
//!   are never converted into confidence or quality percentages.

use crate::evidence::{FieldEvidence, VerificationStatus};
use crate::observation::{Confidence, bound_excerpt};
use crate::pricing_contract::{ComponentComparison, PricingComparisonOutcome};
use crate::reconcile::{DriftKind, ReconciliationResult};
use crate::sources::{FieldCapability, SourceRunReceipt};
use crate::staging_fs::{CatalogSnapshotDigest, StagingRoot, sha256_hex, write_exclusive_new};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Current schema version for serialized `ReviewQueueReport` documents.
pub const REVIEW_QUEUE_SCHEMA_VERSION: u8 = 1;

const DEFAULT_QUALITY_METRICS_UNAVAILABLE_REASON: &str = "precision, recall, and freshness scores are unavailable without an independently verified ground-truth benchmark and live verification baseline; observation counts are never converted into quality percentages";

/// Classification of a review queue entry produced during reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCategory {
    NewProvider,
    NewModel,
    NewAlias,
    ModelChanged,
    PricingDrift,
    LifecycleChanged,
    SourceStale,
    Unverified,
    Unsupported,
    Conflict,
}

impl ReviewCategory {
    /// All review categories in canonical display order.
    pub const ALL: [Self; 10] = [
        Self::NewProvider,
        Self::NewModel,
        Self::NewAlias,
        Self::ModelChanged,
        Self::PricingDrift,
        Self::LifecycleChanged,
        Self::SourceStale,
        Self::Unverified,
        Self::Unsupported,
        Self::Conflict,
    ];

    /// Canonical snake_case identifier for this category.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NewProvider => "new_provider",
            Self::NewModel => "new_model",
            Self::NewAlias => "new_alias",
            Self::ModelChanged => "model_changed",
            Self::PricingDrift => "pricing_drift",
            Self::LifecycleChanged => "lifecycle_changed",
            Self::SourceStale => "source_stale",
            Self::Unverified => "unverified",
            Self::Unsupported => "unsupported",
            Self::Conflict => "conflict",
        }
    }

    /// Fail-closed default review requirement for this category.
    pub const fn default_review_requirement(self) -> ReviewRequirement {
        match self {
            Self::NewProvider
            | Self::NewAlias
            | Self::PricingDrift
            | Self::LifecycleChanged
            | Self::Unverified => ReviewRequirement::HumanApprovalRequired,
            Self::NewModel | Self::ModelChanged => {
                ReviewRequirement::CandidateStagingEligibleAfterReview
            }
            Self::SourceStale | Self::Unsupported => ReviewRequirement::InformationalOnly,
            Self::Conflict => ReviewRequirement::BlockedUntilConflictResolved,
        }
    }
}

impl fmt::Display for ReviewCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReviewCategory {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "new_provider" => Ok(Self::NewProvider),
            "new_model" => Ok(Self::NewModel),
            "new_alias" => Ok(Self::NewAlias),
            "model_changed" => Ok(Self::ModelChanged),
            "pricing_drift" => Ok(Self::PricingDrift),
            "lifecycle_changed" => Ok(Self::LifecycleChanged),
            "source_stale" => Ok(Self::SourceStale),
            "unverified" => Ok(Self::Unverified),
            "unsupported" => Ok(Self::Unsupported),
            "conflict" => Ok(Self::Conflict),
            _ => anyhow::bail!("unknown review category: {s}"),
        }
    }
}

/// Review and staging gate governing how an entry may progress.
///
/// No variant permits automatic acceptance into the trusted catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRequirement {
    HumanApprovalRequired,
    CandidateStagingEligibleAfterReview,
    BlockedUntilConflictResolved,
    InformationalOnly,
}

impl ReviewRequirement {
    /// Canonical snake_case identifier for this requirement.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HumanApprovalRequired => "human_approval_required",
            Self::CandidateStagingEligibleAfterReview => "candidate_staging_eligible_after_review",
            Self::BlockedUntilConflictResolved => "blocked_until_conflict_resolved",
            Self::InformationalOnly => "informational_only",
        }
    }

    /// Whether this requirement requires human review before any staging or catalog change.
    pub const fn requires_human_review(self) -> bool {
        matches!(
            self,
            Self::HumanApprovalRequired
                | Self::CandidateStagingEligibleAfterReview
                | Self::BlockedUntilConflictResolved
        )
    }

    /// Whether this requirement currently blocks staging progression.
    pub const fn blocks_staging(self) -> bool {
        matches!(self, Self::BlockedUntilConflictResolved)
    }

    /// Review requirements never allow auto-acceptance into trusted catalog files.
    pub const fn allows_auto_accept(self) -> bool {
        false
    }
}

impl fmt::Display for ReviewRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Enforces the fail-closed minimum review gate for a given `ReviewCategory`.
///
/// Lifecycle changes, aliases, new providers, pricing drift, and conflicts
/// are never downgraded to `InformationalOnly` or `CandidateStagingEligibleAfterReview`.
pub const fn enforce_review_requirement(
    category: ReviewCategory,
    requested: ReviewRequirement,
) -> ReviewRequirement {
    match category {
        ReviewCategory::Conflict => ReviewRequirement::BlockedUntilConflictResolved,
        ReviewCategory::NewProvider
        | ReviewCategory::NewAlias
        | ReviewCategory::PricingDrift
        | ReviewCategory::LifecycleChanged
        | ReviewCategory::Unverified => match requested {
            ReviewRequirement::BlockedUntilConflictResolved => {
                ReviewRequirement::BlockedUntilConflictResolved
            }
            ReviewRequirement::HumanApprovalRequired
            | ReviewRequirement::CandidateStagingEligibleAfterReview
            | ReviewRequirement::InformationalOnly => ReviewRequirement::HumanApprovalRequired,
        },
        ReviewCategory::NewModel | ReviewCategory::ModelChanged => match requested {
            ReviewRequirement::InformationalOnly => {
                ReviewRequirement::CandidateStagingEligibleAfterReview
            }
            other => other,
        },
        ReviewCategory::SourceStale | ReviewCategory::Unsupported => requested,
    }
}

/// Explicit availability status for precision, recall, and freshness metrics.
///
/// Never fabricates quality percentages or confidence scores from observation counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityMetricsAvailability {
    Unavailable { reason: String },
}

impl QualityMetricsAvailability {
    /// Constructs an `Unavailable` status with a non-empty explanation.
    pub fn unavailable(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        let trimmed = reason.trim();
        if trimmed.is_empty() {
            Self::default()
        } else {
            Self::Unavailable {
                reason: trimmed.to_string(),
            }
        }
    }

    /// Returns the human-readable reason why quality metrics are unavailable.
    pub fn reason(&self) -> &str {
        match self {
            Self::Unavailable { reason } => reason.as_str(),
        }
    }
}

impl Default for QualityMetricsAvailability {
    fn default() -> Self {
        Self::Unavailable {
            reason: DEFAULT_QUALITY_METRICS_UNAVAILABLE_REASON.to_string(),
        }
    }
}

/// A single auditable item queued for human review.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewQueueEntry {
    pub entry_id: String,
    pub provider: String,
    pub model_id: String,
    pub candidate_identity: String,
    pub category: ReviewCategory,
    pub field_id: String,
    pub previous_value: Option<serde_json::Value>,
    pub proposed_value: Option<serde_json::Value>,
    pub evidence: Vec<FieldEvidence>,
    pub conflict_or_failure_reason: Option<String>,
    pub review_requirement: ReviewRequirement,
    pub base_identity: Option<String>,
}

impl ReviewQueueEntry {
    /// Creates a new `ReviewQueueEntry` with a deterministic `entry_id`,
    /// `<provider>/<model_id>` `candidate_identity`, and the category's
    /// fail-closed default `ReviewRequirement`.
    pub fn new(
        provider: impl Into<String>,
        model_id: impl Into<String>,
        category: ReviewCategory,
        field_id: impl Into<String>,
    ) -> Self {
        let provider = provider.into();
        let model_id = model_id.into();
        let candidate_identity = format!("{provider}/{model_id}");
        let mut entry = Self {
            entry_id: String::new(),
            provider,
            model_id,
            candidate_identity,
            category,
            field_id: field_id.into(),
            previous_value: None,
            proposed_value: None,
            evidence: Vec::new(),
            conflict_or_failure_reason: None,
            review_requirement: category.default_review_requirement(),
            base_identity: None,
        };
        entry.recompute_entry_id();
        entry
    }

    /// Attaches the catalog's prior value and updates the deterministic `entry_id`.
    pub fn with_previous_value(mut self, previous_value: Option<serde_json::Value>) -> Self {
        self.previous_value = previous_value;
        self.recompute_entry_id();
        self
    }

    /// Attaches the proposed candidate value and updates the deterministic `entry_id`.
    pub fn with_proposed_value(mut self, proposed_value: Option<serde_json::Value>) -> Self {
        self.proposed_value = proposed_value;
        self.recompute_entry_id();
        self
    }

    /// Attaches supporting `FieldEvidence` records.
    ///
    /// If any evidence record carries `VerificationStatus::Conflicting` or a
    /// `ConflictDetail` and no `conflict_or_failure_reason` is set yet, the
    /// reason is populated from the first conflict detail.
    pub fn with_evidence(mut self, evidence: Vec<FieldEvidence>) -> Self {
        if self.conflict_or_failure_reason.is_none() {
            self.conflict_or_failure_reason = first_conflict_reason(&evidence);
        }
        self.evidence = evidence;
        self.recompute_entry_id();
        self
    }

    /// Attaches a conflict, staleness, or failure explanation and updates `entry_id`.
    pub fn with_reason(mut self, reason: Option<String>) -> Self {
        self.conflict_or_failure_reason = reason.and_then(|r| {
            let trimmed = r.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        });
        self.recompute_entry_id();
        self
    }

    /// Sets the review requirement while enforcing the fail-closed minimum for `category`.
    pub fn with_review_requirement(mut self, requirement: ReviewRequirement) -> Self {
        self.review_requirement = enforce_review_requirement(self.category, requirement);
        self
    }

    /// Sets the catalog snapshot or Git SHA `base_identity` and updates `entry_id`.
    pub fn with_base_identity(mut self, base_identity: Option<String>) -> Self {
        self.base_identity = base_identity;
        self.recompute_entry_id();
        self
    }

    /// Builds a review entry for an unsupported field capability observation.
    pub fn unsupported_field(
        provider: impl Into<String>,
        model_id: impl Into<String>,
        capability: FieldCapability,
        reason: impl Into<String>,
        evidence: Vec<FieldEvidence>,
        base_identity: Option<String>,
    ) -> Self {
        Self::new(
            provider,
            model_id,
            ReviewCategory::Unsupported,
            capability.as_str(),
        )
        .with_reason(Some(reason.into()))
        .with_evidence(evidence)
        .with_base_identity(base_identity)
    }

    /// Maps a `ComponentComparison` from `pricing_contract` to a `ReviewQueueEntry`
    /// when review or human attention is required.
    ///
    /// Returns `None` for `PricingComparisonOutcome::EquivalentNormalizedPrice`.
    pub fn from_pricing_comparison(
        provider: impl Into<String>,
        model_id: impl Into<String>,
        field_id: impl Into<String>,
        comparison: &ComponentComparison,
        evidence: Vec<FieldEvidence>,
        base_identity: Option<String>,
    ) -> Option<Self> {
        let provider = provider.into();
        let model_id = model_id.into();
        let field_id = field_id.into();

        let entry = match &comparison.outcome {
            PricingComparisonOutcome::EquivalentNormalizedPrice => return None,
            PricingComparisonOutcome::ComparableChange {
                old_rate,
                new_rate,
                unit_note,
            } => {
                let prev = serde_json::json!({
                    "meter": comparison.meter,
                    "direction": comparison.direction,
                    "modality": comparison.modality,
                    "qualifiers": comparison.qualifiers,
                    "rate": old_rate.to_canonical_string(),
                    "unit_note": unit_note,
                });
                let next = serde_json::json!({
                    "meter": comparison.meter,
                    "direction": comparison.direction,
                    "modality": comparison.modality,
                    "qualifiers": comparison.qualifiers,
                    "rate": new_rate.to_canonical_string(),
                    "unit_note": unit_note,
                });
                Self::new(provider, model_id, ReviewCategory::PricingDrift, field_id)
                    .with_previous_value(Some(prev))
                    .with_proposed_value(Some(next))
                    .with_reason(Some(format!(
                        "pricing drift detected ({unit_note}): {} -> {}",
                        old_rate.to_canonical_string(),
                        new_rate.to_canonical_string()
                    )))
                    .with_review_requirement(ReviewRequirement::HumanApprovalRequired)
                    .with_evidence(evidence)
                    .with_base_identity(base_identity)
            }
            PricingComparisonOutcome::ConflictingSource { reason } => {
                Self::new(provider, model_id, ReviewCategory::Conflict, field_id)
                    .with_reason(Some(reason.clone()))
                    .with_review_requirement(ReviewRequirement::BlockedUntilConflictResolved)
                    .with_evidence(evidence)
                    .with_base_identity(base_identity)
            }
            PricingComparisonOutcome::IncompatibleDimensions { reason }
            | PricingComparisonOutcome::AmbiguousTier { reason }
            | PricingComparisonOutcome::UnknownState { reason } => {
                Self::new(provider, model_id, ReviewCategory::Unverified, field_id)
                    .with_reason(Some(reason.clone()))
                    .with_review_requirement(ReviewRequirement::HumanApprovalRequired)
                    .with_evidence(evidence)
                    .with_base_identity(base_identity)
            }
            PricingComparisonOutcome::MissingObservation => Self::new(
                provider,
                model_id,
                ReviewCategory::SourceStale,
                field_id,
            )
            .with_reason(Some(
                "catalog pricing component missing from current run observations; never infer retirement or zero price"
                    .to_string(),
            ))
            .with_review_requirement(ReviewRequirement::InformationalOnly)
            .with_evidence(evidence)
            .with_base_identity(base_identity),
        };

        Some(entry)
    }

    /// Maps a non-complete `SourceRunReceipt` to a source-level review entry when
    /// blocked, failed, unsupported, unverified, or empty.
    pub fn from_source_receipt_issue(
        receipt: &SourceRunReceipt,
        base_identity: Option<String>,
    ) -> Option<Self> {
        use crate::sources::SourceOutcome;

        let (category, default_reason) = match receipt.outcome {
            SourceOutcome::Blocked | SourceOutcome::Failed => (
                ReviewCategory::SourceStale,
                format!(
                    "source '{}' ({}) ended with outcome '{}'",
                    receipt.source_id, receipt.source_url, receipt.outcome
                ),
            ),
            SourceOutcome::Unsupported => (
                ReviewCategory::Unsupported,
                format!(
                    "source '{}' ({}) is marked unsupported",
                    receipt.source_id, receipt.source_url
                ),
            ),
            SourceOutcome::Unverified | SourceOutcome::NoDiscovery => (
                ReviewCategory::Unverified,
                format!(
                    "source '{}' ({}) ended with outcome '{}'",
                    receipt.source_id, receipt.source_url, receipt.outcome
                ),
            ),
            SourceOutcome::Complete | SourceOutcome::Partial | SourceOutcome::NotRun => {
                return None;
            }
        };

        let reason = receipt
            .error
            .clone()
            .filter(|e| !e.trim().is_empty())
            .unwrap_or(default_reason);

        let entry = Self::new(
            receipt.provider_id.clone(),
            "*",
            category,
            format!("source.{}", receipt.source_id),
        )
        .with_reason(Some(reason))
        .with_base_identity(base_identity);

        Some(entry)
    }

    /// Computes the deterministic canonical `entry_id` from stable identity fields.
    pub fn compute_canonical_entry_id(&self) -> String {
        let mut buf = Vec::new();
        push_len_prefixed(&mut buf, &self.provider);
        push_len_prefixed(&mut buf, &self.model_id);
        push_len_prefixed(&mut buf, self.category.as_str());
        push_len_prefixed(&mut buf, &self.field_id);

        let prev_json = self.previous_value.as_ref().map(canonical_json_string);
        push_opt_len_prefixed(&mut buf, prev_json.as_deref());

        let next_json = self.proposed_value.as_ref().map(canonical_json_string);
        push_opt_len_prefixed(&mut buf, next_json.as_deref());

        push_opt_len_prefixed(&mut buf, self.conflict_or_failure_reason.as_deref());
        push_opt_len_prefixed(&mut buf, self.base_identity.as_deref());

        let digest = sha256_hex(&buf);
        format!("rq-{}", &digest[..32])
    }

    /// Recomputes and stores `entry_id` and normalizes `candidate_identity` and
    /// `review_requirement`.
    pub fn recompute_entry_id(&mut self) {
        self.candidate_identity = format!("{}/{}", self.provider, self.model_id);
        self.review_requirement =
            enforce_review_requirement(self.category, self.review_requirement);
        self.entry_id = self.compute_canonical_entry_id();
    }

    fn normalize_for_report(&mut self, report_base_identity: Option<&str>) {
        if self.base_identity.is_none()
            && let Some(base) = report_base_identity
        {
            self.base_identity = Some(base.to_string());
        }
        if self.conflict_or_failure_reason.is_none() {
            self.conflict_or_failure_reason = first_conflict_reason(&self.evidence);
        }
        sort_evidence(&mut self.evidence);
        self.recompute_entry_id();
    }
}

/// Deterministic, auditable review queue report emitted by scraper reconciliation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewQueueReport {
    pub schema_version: u8,
    pub run_id: String,
    pub generated_at: String,
    pub base_identity: Option<String>,
    pub quality_metrics: QualityMetricsAvailability,
    pub counts_by_category: BTreeMap<String, usize>,
    pub entries: Vec<ReviewQueueEntry>,
}

impl ReviewQueueReport {
    /// Creates an empty `ReviewQueueReport` with `quality_metrics` explicitly marked
    /// `Unavailable`.
    pub fn new(
        run_id: impl Into<String>,
        generated_at: impl Into<String>,
        base_identity: Option<String>,
    ) -> Self {
        Self {
            schema_version: REVIEW_QUEUE_SCHEMA_VERSION,
            run_id: run_id.into(),
            generated_at: generated_at.into(),
            base_identity,
            quality_metrics: QualityMetricsAvailability::default(),
            counts_by_category: BTreeMap::new(),
            entries: Vec::new(),
        }
    }

    /// Creates an empty `ReviewQueueReport` anchored to a `CatalogSnapshotDigest`.
    pub fn from_catalog_digest(
        run_id: impl Into<String>,
        generated_at: impl Into<String>,
        digest: &CatalogSnapshotDigest,
    ) -> Self {
        Self::new(
            run_id,
            generated_at,
            Some(format!("catalog-sha256:{}", digest.sha256)),
        )
    }

    /// Builds a deterministic `ReviewQueueReport` from a `ReconciliationResult`
    /// and its associated `SourceRunReceipt`s.
    pub fn from_reconciliation(
        run_id: impl Into<String>,
        generated_at: impl Into<String>,
        base_identity: Option<String>,
        reconciliation: &ReconciliationResult,
        source_receipts: &[SourceRunReceipt],
    ) -> Self {
        let mut report = Self::new(run_id, generated_at, base_identity);

        for finding in &reconciliation.findings {
            let category = match finding.kind {
                DriftKind::NewProvider => ReviewCategory::NewProvider,
                DriftKind::NewModel => ReviewCategory::NewModel,
                DriftKind::NewAlias => ReviewCategory::NewAlias,
                DriftKind::ModelChanged => ReviewCategory::ModelChanged,
                DriftKind::PricingDrift => ReviewCategory::PricingDrift,
                DriftKind::LifecycleChanged => ReviewCategory::LifecycleChanged,
                DriftKind::SourceStale => ReviewCategory::SourceStale,
                DriftKind::Unverified => ReviewCategory::Unverified,
                DriftKind::Unsupported => ReviewCategory::Unsupported,
                DriftKind::Conflict => ReviewCategory::Conflict,
            };
            let model_id = finding
                .model_id
                .clone()
                .unwrap_or_else(|| "__provider__".to_string());
            let field_id = finding
                .field_id
                .clone()
                .unwrap_or_else(|| "__model__".to_string());

            let matching_evidence: Vec<FieldEvidence> = reconciliation
                .field_evidence
                .iter()
                .filter(|ev| {
                    ev.provider == finding.provider
                        && (finding.model_id.is_none() || ev.model_id == model_id)
                        && (finding.field_id.is_none()
                            || ev.field_id == field_id
                            || ev.field_id.starts_with(&format!("{field_id}.")))
                })
                .cloned()
                .collect();

            let mut entry =
                ReviewQueueEntry::new(finding.provider.clone(), model_id, category, field_id)
                    .with_previous_value(
                        finding
                            .protected_catalog_value
                            .as_ref()
                            .map(|v| serde_json::Value::String(v.clone())),
                    )
                    .with_proposed_value(
                        finding
                            .observed_value
                            .as_ref()
                            .map(|v| serde_json::Value::String(v.clone())),
                    )
                    .with_evidence(matching_evidence)
                    .with_reason(Some(finding.summary.clone()));

            if finding.requires_human_review {
                entry = entry.with_review_requirement(ReviewRequirement::HumanApprovalRequired);
            }
            report.push_entry(entry);
        }

        for receipt in source_receipts {
            if let Some(entry) = ReviewQueueEntry::from_source_receipt_issue(receipt, None) {
                report.push_entry(entry);
            }
        }

        report.finalize_sorted();
        report
    }

    /// Overrides the `Unavailable` explanation on `quality_metrics`.
    pub fn with_quality_metrics(mut self, quality_metrics: QualityMetricsAvailability) -> Self {
        self.quality_metrics = quality_metrics;
        self
    }

    /// Normalizes and appends an entry, enforcing fail-closed review requirements
    /// and updating `counts_by_category`.
    pub fn push_entry(&mut self, mut entry: ReviewQueueEntry) {
        entry.normalize_for_report(self.base_identity.as_deref());
        *self
            .counts_by_category
            .entry(entry.category.as_str().to_string())
            .or_insert(0) += 1;
        self.entries.push(entry);
    }

    /// Normalizes all entries, sorts evidence deterministically within each entry,
    /// sorts `entries` by `(provider, model_id, category, field_id, entry_id)`,
    /// and rebuilds `counts_by_category`.
    pub fn finalize_sorted(&mut self) {
        let base = self.base_identity.clone();
        for entry in &mut self.entries {
            entry.normalize_for_report(base.as_deref());
        }

        self.entries.sort_by(cmp_entries_deterministically);

        let mut counts = BTreeMap::new();
        for entry in &self.entries {
            *counts
                .entry(entry.category.as_str().to_string())
                .or_insert(0) += 1;
        }
        self.counts_by_category = counts;
    }

    /// Serializes the report as pretty-printed JSON.
    pub fn to_pretty_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing ReviewQueueReport to pretty JSON")
    }

    /// Exclusively writes the pretty JSON report inside an isolated `StagingRoot`.
    pub fn write_to_staging(&self, staging: &mut StagingRoot, rel_path: &Path) -> Result<PathBuf> {
        let json = self.to_pretty_json()?;
        write_exclusive_new(staging, rel_path, json.as_bytes())
    }

    /// Renders a stable, deterministic human-readable Markdown summary.
    pub fn render_human_summary(&self) -> String {
        let mut out = String::new();
        out.push_str("# Almanac Review Queue Report\n\n");
        out.push_str(&format!("- schema_version: {}\n", self.schema_version));
        out.push_str(&format!(
            "- run_id: {}\n",
            sanitize_single_line(&self.run_id)
        ));
        out.push_str(&format!(
            "- generated_at: {}\n",
            sanitize_single_line(&self.generated_at)
        ));
        out.push_str(&format!(
            "- base_identity: {}\n",
            self.base_identity
                .as_deref()
                .map(sanitize_single_line)
                .unwrap_or_else(|| "none".to_string())
        ));
        out.push_str(&format!("- total_entries: {}\n", self.entries.len()));
        out.push_str(&format!(
            "- quality_metrics: UNAVAILABLE ({})\n\n",
            sanitize_single_line(self.quality_metrics.reason())
        ));

        let mut category_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut requirement_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        for entry in &self.entries {
            *category_counts.entry(entry.category.as_str()).or_insert(0) += 1;
            *requirement_counts
                .entry(entry.review_requirement.as_str())
                .or_insert(0) += 1;
        }

        out.push_str("## Counts by Category\n\n");
        for category in ReviewCategory::ALL {
            let key = category.as_str();
            let count = category_counts
                .get(key)
                .copied()
                .or_else(|| self.counts_by_category.get(key).copied())
                .unwrap_or(0);
            out.push_str(&format!("- {key}: {count}\n"));
        }

        out.push_str("\n## Counts by Review Requirement\n\n");
        for requirement in [
            ReviewRequirement::HumanApprovalRequired,
            ReviewRequirement::CandidateStagingEligibleAfterReview,
            ReviewRequirement::BlockedUntilConflictResolved,
            ReviewRequirement::InformationalOnly,
        ] {
            let key = requirement.as_str();
            let count = requirement_counts.get(key).copied().unwrap_or(0);
            out.push_str(&format!("- {key}: {count}\n"));
        }

        out.push_str("\n## Entries\n\n");
        if self.entries.is_empty() {
            out.push_str("No review queue entries.\n");
            return out;
        }

        let mut ordered: Vec<&ReviewQueueEntry> = self.entries.iter().collect();
        ordered.sort_by(|a, b| cmp_entries_deterministically(a, b));

        for entry in ordered {
            let candidate_id = if entry.candidate_identity.is_empty() {
                format!("{}/{}", entry.provider, entry.model_id)
            } else {
                entry.candidate_identity.clone()
            };
            out.push_str(&format!(
                "### {} | {} | {}\n\n",
                sanitize_single_line(&candidate_id),
                entry.category,
                sanitize_single_line(&entry.field_id)
            ));
            out.push_str(&format!(
                "- entry_id: `{}`\n",
                sanitize_single_line(&entry.entry_id)
            ));
            out.push_str(&format!(
                "- review_requirement: `{}`\n",
                entry.review_requirement
            ));
            out.push_str(&format!(
                "- base_identity: `{}`\n",
                entry
                    .base_identity
                    .as_deref()
                    .map(sanitize_single_line)
                    .unwrap_or_else(|| "none".to_string())
            ));
            out.push_str(&format!(
                "- previous_value: `{}`\n",
                entry
                    .previous_value
                    .as_ref()
                    .map(canonical_json_string)
                    .unwrap_or_else(|| "none".to_string())
            ));
            out.push_str(&format!(
                "- proposed_value: `{}`\n",
                entry
                    .proposed_value
                    .as_ref()
                    .map(canonical_json_string)
                    .unwrap_or_else(|| "none".to_string())
            ));
            if let Some(reason) = &entry.conflict_or_failure_reason {
                out.push_str(&format!("- reason: {}\n", sanitize_single_line(reason)));
            }
            out.push_str(&format!("- evidence ({}):\n", entry.evidence.len()));

            let mut sorted_ev: Vec<&FieldEvidence> = entry.evidence.iter().collect();
            sorted_ev.sort_by(|a, b| cmp_evidence_deterministically(a, b));

            for ev in sorted_ev {
                out.push_str(&format!(
                    "  - [{}] source_id={} confidence={} verification={} retrieved_at={} parser={}@{} url={}\n",
                    ev.source_kind,
                    sanitize_single_line(&ev.source_id),
                    confidence_label(ev.confidence),
                    verification_status_label(ev.verification_status),
                    sanitize_single_line(&ev.retrieved_at),
                    sanitize_single_line(&ev.parser_id),
                    sanitize_single_line(&ev.parser_version),
                    sanitize_single_line(&ev.source_url),
                ));
                out.push_str(&format!(
                    "    - normalized_value: `{}`\n",
                    canonical_json_string(&ev.normalized_value)
                ));
                if let Some(receipt_ref) = &ev.fetch_receipt_ref {
                    out.push_str(&format!(
                        "    - fetch_receipt_ref: `{}`\n",
                        sanitize_single_line(receipt_ref)
                    ));
                }
                if let Some(excerpt) = &ev.raw_excerpt {
                    let clean_excerpt = bound_excerpt(excerpt);
                    if !clean_excerpt.is_empty() {
                        out.push_str(&format!("    - raw_excerpt: \"{clean_excerpt}\"\n"));
                    }
                }
                if let Some(conflict) = &ev.conflict {
                    let competing = conflict
                        .competing_sources
                        .iter()
                        .map(|s| sanitize_single_line(s))
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push_str(&format!(
                        "    - conflict: {} (competing_sources: [{}])\n",
                        sanitize_single_line(&conflict.reason),
                        competing
                    ));
                }
            }
            out.push('\n');
        }

        out
    }
}

fn cmp_entries_deterministically(a: &ReviewQueueEntry, b: &ReviewQueueEntry) -> std::cmp::Ordering {
    a.provider
        .cmp(&b.provider)
        .then_with(|| a.model_id.cmp(&b.model_id))
        .then_with(|| a.category.cmp(&b.category))
        .then_with(|| a.field_id.cmp(&b.field_id))
        .then_with(|| a.entry_id.cmp(&b.entry_id))
}

fn sort_evidence(evidence: &mut [FieldEvidence]) {
    evidence.sort_by(cmp_evidence_deterministically);
}

fn cmp_evidence_deterministically(a: &FieldEvidence, b: &FieldEvidence) -> std::cmp::Ordering {
    a.source_id
        .cmp(&b.source_id)
        .then_with(|| a.source_url.cmp(&b.source_url))
        .then_with(|| a.field_id.cmp(&b.field_id))
        .then_with(|| a.retrieved_at.cmp(&b.retrieved_at))
        .then_with(|| a.parser_id.cmp(&b.parser_id))
        .then_with(|| a.parser_version.cmp(&b.parser_version))
        .then_with(|| {
            canonical_json_string(&a.normalized_value)
                .cmp(&canonical_json_string(&b.normalized_value))
        })
        .then_with(|| {
            a.raw_excerpt
                .as_deref()
                .unwrap_or("")
                .cmp(b.raw_excerpt.as_deref().unwrap_or(""))
        })
}

fn first_conflict_reason(evidence: &[FieldEvidence]) -> Option<String> {
    for ev in evidence {
        if let Some(conflict) = &ev.conflict {
            let competing = conflict.competing_sources.join(", ");
            if competing.is_empty() {
                return Some(conflict.reason.clone());
            }
            return Some(format!(
                "{} (competing sources: {competing})",
                conflict.reason
            ));
        }
    }
    if evidence
        .iter()
        .any(|ev| ev.verification_status == VerificationStatus::Conflicting)
    {
        return Some("conflicting field evidence detected across sources".to_string());
    }
    None
}

fn confidence_label(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Official => "official",
        Confidence::Inferred => "inferred",
        Confidence::Community => "community",
        Confidence::Unknown => "unknown",
    }
}

fn verification_status_label(status: VerificationStatus) -> &'static str {
    match status {
        VerificationStatus::UnverifiedCandidate => "unverified_candidate",
        VerificationStatus::CatalogVerified => "catalog_verified",
        VerificationStatus::Conflicting => "conflicting",
        VerificationStatus::Rejected => "rejected",
    }
}

fn sanitize_single_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch);
    }
    out
}

fn push_len_prefixed(buf: &mut Vec<u8>, value: &str) {
    buf.extend_from_slice(&(value.len() as u64).to_le_bytes());
    buf.extend_from_slice(value.as_bytes());
}

fn push_opt_len_prefixed(buf: &mut Vec<u8>, value: Option<&str>) {
    match value {
        Some(s) => {
            buf.push(1);
            push_len_prefixed(buf, s);
        }
        None => buf.push(0),
    }
}

fn canonical_json_string(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_canonical_json(value, &mut out);
    out
}

fn write_canonical_json(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_) => {
            out.push_str(&value.to_string());
        }
        serde_json::Value::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        serde_json::Value::Object(map) => {
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            out.push('{');
            for (idx, (key, val)) in entries.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if let Ok(encoded_key) = serde_json::to_string(key) {
                    out.push_str(&encoded_key);
                }
                out.push(':');
                write_canonical_json(val, out);
            }
            out.push('}');
        }
    }
}

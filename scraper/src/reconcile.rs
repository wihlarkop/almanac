use crate::catalog::{CatalogEntry, CatalogSnapshot, PricingState};
use crate::evidence::{ConflictDetail, FieldEvidence, PricingDimensionMeta, VerificationStatus};
use crate::observation::{
    Confidence, FieldState, ModelObservationBundle, ObservedDecisionApi, ObservedField,
    ObservedLifecycle, ObservedModalities, ObservedParameters, PricingDimensionObservation,
    bound_excerpt,
};
use crate::pricing_contract::{
    BillingDirection, ChargeComponent, ComponentComparison, ComponentState, OfferComparison,
    OfferConfidence, OfferKey, OfferMatchStatus, PricingComparisonOutcome, PricingModality,
    PricingOffer, SellerRole, compare_components, compare_offer_lists,
    legacy_pricing_to_components,
};
use crate::sources::{SourceAuthority, SourceOutcome, SourceRunReceipt};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Classification of catalog drift, new discoveries, and verification/conflict issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftKind {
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

/// Actionable drift or review item produced by reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftFinding {
    pub kind: DriftKind,
    pub provider: String,
    pub model_id: Option<String>,
    pub field_id: Option<String>,
    pub summary: String,
    pub protected_catalog_value: Option<String>,
    pub observed_value: Option<String>,
    pub source_urls: Vec<String>,
    pub requires_human_review: bool,
}

/// Preserved field-level contradiction across competing observations or catalog identities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldConflict {
    pub field_id: String,
    pub detail: ConflictDetail,
    pub competing_values: Vec<serde_json::Value>,
}

/// Reconciled model candidate combining deterministic observation normalization with
/// verified-catalog field protection and exact pricing comparisons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconciledCandidate {
    pub provider: String,
    pub model_id: String,
    pub catalog_exists: bool,
    pub catalog_official: bool,
    pub verification_status: VerificationStatus,
    pub display_name: Option<String>,
    pub model_family: Option<String>,
    pub aliases: Vec<String>,
    pub replacement: Option<String>,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub lifecycle_status: ObservedLifecycle,
    pub release_date: Option<String>,
    pub deprecation_date: Option<String>,
    pub sunset_date: Option<String>,
    pub modalities: Option<ObservedModalities>,
    pub capabilities: BTreeMap<String, bool>,
    pub parameters: Option<ObservedParameters>,
    pub endpoint_family: Option<String>,
    #[serde(default)]
    pub supported_endpoint_families: Vec<String>,
    #[serde(default)]
    pub decision_api: Option<ObservedDecisionApi>,
    pub pricing_offers: Vec<PricingOffer>,
    pub pricing_comparisons: Vec<OfferComparison>,
    /// Populated strictly from `CatalogEntry::last_verified` when the catalog
    /// record is verified; never promoted from `retrieved_at`.
    pub verified_at: Option<String>,
    pub source_urls: Vec<String>,
    pub conflicts: Vec<FieldConflict>,
    pub protected_fields: Vec<String>,
}

/// Complete deterministic output of BE-19 observation reconciliation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconciliationResult {
    pub candidates: Vec<ReconciledCandidate>,
    pub field_evidence: Vec<FieldEvidence>,
    pub findings: Vec<DriftFinding>,
    pub warnings: Vec<String>,
}

/// Deterministically reconciles typed observation bundles and source execution receipts
/// against a catalog snapshot without overwriting verified catalog facts or inferring
/// retirement from incomplete sources.
pub fn reconcile_observations(
    bundles: &[ModelObservationBundle],
    source_receipts: &[SourceRunReceipt],
    snapshot: &CatalogSnapshot,
) -> ReconciliationResult {
    let mut findings: Vec<DriftFinding> = Vec::new();
    let mut warnings_set: BTreeSet<String> = BTreeSet::new();
    let mut all_evidence: Vec<FieldEvidence> = Vec::new();

    // Index source receipts deterministically and surface stale/failed/unsupported runs.
    let mut receipts_by_key: BTreeMap<(&str, &str), Vec<&SourceRunReceipt>> = BTreeMap::new();
    let mut incomplete_providers: BTreeSet<String> = BTreeSet::new();
    let mut non_complete_sources: BTreeMap<(&str, &str), SourceOutcome> = BTreeMap::new();

    let mut sorted_receipts: Vec<&SourceRunReceipt> = source_receipts.iter().collect();
    sorted_receipts.sort_by(|a, b| {
        (&a.provider_id, &a.source_id, &a.source_url, &a.retrieved_at).cmp(&(
            &b.provider_id,
            &b.source_id,
            &b.source_url,
            &b.retrieved_at,
        ))
    });

    for receipt in sorted_receipts {
        receipts_by_key
            .entry((receipt.provider_id.as_str(), receipt.source_id.as_str()))
            .or_default()
            .push(receipt);

        for w in &receipt.warnings {
            warnings_set.insert(format!(
                "[{} / {}] {}",
                receipt.provider_id, receipt.source_id, w
            ));
        }

        if receipt.retrieved_at.trim().is_empty() {
            findings.push(DriftFinding {
                kind: DriftKind::SourceStale,
                provider: receipt.provider_id.clone(),
                model_id: None,
                field_id: None,
                summary: format!(
                    "source '{}' has empty retrieved_at timestamp; freshness cannot be verified",
                    receipt.source_id
                ),
                protected_catalog_value: None,
                observed_value: None,
                source_urls: vec![receipt.source_url.clone()],
                requires_human_review: true,
            });
        }

        match receipt.outcome {
            SourceOutcome::Complete => {}
            SourceOutcome::Unsupported => {
                incomplete_providers.insert(receipt.provider_id.clone());
                non_complete_sources.insert(
                    (receipt.provider_id.as_str(), receipt.source_id.as_str()),
                    receipt.outcome,
                );
                let detail = receipt
                    .error
                    .as_deref()
                    .unwrap_or("source marked unsupported");
                findings.push(DriftFinding {
                    kind: DriftKind::Unsupported,
                    provider: receipt.provider_id.clone(),
                    model_id: None,
                    field_id: None,
                    summary: format!("source '{}' unsupported: {}", receipt.source_id, detail),
                    protected_catalog_value: None,
                    observed_value: None,
                    source_urls: vec![receipt.source_url.clone()],
                    requires_human_review: false,
                });
            }
            SourceOutcome::Unverified => {
                incomplete_providers.insert(receipt.provider_id.clone());
                non_complete_sources.insert(
                    (receipt.provider_id.as_str(), receipt.source_id.as_str()),
                    receipt.outcome,
                );
                let detail = receipt
                    .error
                    .as_deref()
                    .unwrap_or("source outcome is unverified");
                findings.push(DriftFinding {
                    kind: DriftKind::Unverified,
                    provider: receipt.provider_id.clone(),
                    model_id: None,
                    field_id: None,
                    summary: format!("source '{}' unverified: {}", receipt.source_id, detail),
                    protected_catalog_value: None,
                    observed_value: None,
                    source_urls: vec![receipt.source_url.clone()],
                    requires_human_review: true,
                });
            }
            other @ (SourceOutcome::Partial
            | SourceOutcome::Failed
            | SourceOutcome::Blocked
            | SourceOutcome::NoDiscovery
            | SourceOutcome::NotRun) => {
                incomplete_providers.insert(receipt.provider_id.clone());
                non_complete_sources.insert(
                    (receipt.provider_id.as_str(), receipt.source_id.as_str()),
                    other,
                );
                let detail = receipt.error.as_deref().unwrap_or(other.as_str());
                warnings_set.insert(format!(
                    "provider '{}' source '{}' ended with outcome '{}'; lifecycle retirement will not be inferred",
                    receipt.provider_id, receipt.source_id, other
                ));
                findings.push(DriftFinding {
                    kind: DriftKind::SourceStale,
                    provider: receipt.provider_id.clone(),
                    model_id: None,
                    field_id: None,
                    summary: format!(
                        "source '{}' did not complete cleanly ({}): {}",
                        receipt.source_id, other, detail
                    ),
                    protected_catalog_value: None,
                    observed_value: None,
                    source_urls: vec![receipt.source_url.clone()],
                    requires_human_review: true,
                });
            }
        }
    }

    // Deterministically group bundles by (provider, model_id).
    let mut grouped: BTreeMap<(String, String), Vec<&ModelObservationBundle>> = BTreeMap::new();
    for bundle in bundles {
        grouped
            .entry((bundle.provider.clone(), bundle.model_id.clone()))
            .or_default()
            .push(bundle);
    }

    // Pre-index cross-provider new model_id collisions and cross-model new alias collisions in the same run.
    let mut new_model_providers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut proposed_new_alias_targets: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> =
        BTreeMap::new();
    for ((provider, model_id), list) in &grouped {
        if !snapshot.models.contains_key(model_id) {
            new_model_providers
                .entry(model_id.clone())
                .or_default()
                .insert(provider.clone());
        }
        for bundle in list {
            for field in &bundle.aliases {
                if let FieldState::Known(raw_alias) = &field.state {
                    let alias = raw_alias.trim();
                    if alias.is_empty()
                        || alias == model_id
                        || snapshot.models.contains_key(alias)
                        || snapshot.aliases.contains_key(alias)
                    {
                        continue;
                    }
                    proposed_new_alias_targets
                        .entry(alias.to_string())
                        .or_default()
                        .entry(model_id.clone())
                        .or_default()
                        .insert(format_source_tag(field));
                }
            }
        }
    }

    // Detect NewProvider once per unknown provider in deterministic order.
    let mut new_providers_seen: BTreeSet<String> = BTreeSet::new();
    for (provider, _) in grouped.keys() {
        if !snapshot.providers.contains(provider) && new_providers_seen.insert(provider.clone()) {
            let mut urls: BTreeSet<String> = BTreeSet::new();
            for ((p, _), list) in &grouped {
                if p == provider {
                    for b in list {
                        urls.insert(b.source_url.clone());
                    }
                }
            }
            findings.push(DriftFinding {
                kind: DriftKind::NewProvider,
                provider: provider.clone(),
                model_id: None,
                field_id: None,
                summary: format!("provider '{provider}' is not present in providers/"),
                protected_catalog_value: None,
                observed_value: Some(provider.clone()),
                source_urls: urls.into_iter().collect(),
                requires_human_review: true,
            });
        }
    }

    let mut candidates = Vec::with_capacity(grouped.len());

    for ((provider, model_id), mut group_bundles) in grouped {
        group_bundles.sort_by(|a, b| {
            (&a.source_id, &a.source_url, &a.retrieved_at, &a.parser_id).cmp(&(
                &b.source_id,
                &b.source_url,
                &b.retrieved_at,
                &b.parser_id,
            ))
        });

        let mut source_urls_set: BTreeSet<String> = BTreeSet::new();
        for b in &group_bundles {
            source_urls_set.insert(b.source_url.clone());
        }
        let source_urls: Vec<String> = source_urls_set.into_iter().collect();

        let receipt_ref_for =
            |b: &ModelObservationBundle, field_source_url: &str| -> Option<String> {
                let receipts = receipts_by_key.get(&(b.provider.as_str(), b.source_id.as_str()))?;
                resolve_fetch_receipt_ref(receipts, field_source_url)
            };

        let mut conflicts: Vec<FieldConflict> = Vec::new();
        let mut protected_fields: BTreeSet<String> = BTreeSet::new();
        let mut model_evidence: Vec<FieldEvidence> = Vec::new();
        let mut has_conflict = false;

        // Check catalog identity and provider collision.
        let raw_catalog_entry = snapshot.models.get(&model_id);
        let provider_collision = raw_catalog_entry
            .filter(|entry| entry.provider != provider)
            .map(|entry| entry.provider.clone());

        let catalog_entry: Option<&CatalogEntry> = if let Some(colliding_provider) =
            &provider_collision
        {
            has_conflict = true;
            let detail = ConflictDetail {
                reason: format!(
                    "model_id '{model_id}' already exists under provider '{colliding_provider}', cannot assign to '{provider}'"
                ),
                competing_sources: source_urls.clone(),
            };
            conflicts.push(FieldConflict {
                field_id: "provider".to_string(),
                detail,
                competing_values: vec![
                    serde_json::Value::String(colliding_provider.clone()),
                    serde_json::Value::String(provider.clone()),
                ],
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: Some("provider".to_string()),
                summary: format!(
                    "provider/model identity collision for '{model_id}': observed='{provider}', catalog='{colliding_provider}'"
                ),
                protected_catalog_value: Some(colliding_provider.clone()),
                observed_value: Some(provider.clone()),
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
            None
        } else {
            raw_catalog_entry
        };

        let catalog_exists = catalog_entry.is_some();
        let catalog_official = catalog_entry.is_some_and(CatalogEntry::is_official);
        let catalog_verified_at = catalog_entry.and_then(|e| e.last_verified.clone());

        let duplicate_new_model_collision = new_model_providers
            .get(&model_id)
            .is_some_and(|providers| providers.len() > 1);
        if duplicate_new_model_collision {
            has_conflict = true;
            let competing_providers: Vec<String> = new_model_providers
                .get(&model_id)
                .into_iter()
                .flat_map(|s| s.iter().cloned())
                .collect();
            let detail = ConflictDetail {
                reason: format!(
                    "new model_id '{model_id}' is proposed across multiple providers in the same run: {}",
                    competing_providers.join(", ")
                ),
                competing_sources: source_urls.clone(),
            };
            conflicts.push(FieldConflict {
                field_id: "provider".to_string(),
                detail,
                competing_values: competing_providers
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: Some("provider".to_string()),
                summary: format!(
                    "duplicate new model_id '{model_id}' proposed across multiple providers in the same run: {}",
                    competing_providers.join(", ")
                ),
                protected_catalog_value: None,
                observed_value: Some(provider.clone()),
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
        }

        if !catalog_exists && provider_collision.is_none() && !duplicate_new_model_collision {
            findings.push(DriftFinding {
                kind: DriftKind::NewModel,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: None,
                summary: format!("new model candidate '{provider}/{model_id}' not in catalog"),
                protected_catalog_value: None,
                observed_value: Some(model_id.clone()),
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
        }

        // Check if canonical model_id collides with an existing alias key.
        if let Some(existing_target) = snapshot.aliases.get(&model_id) {
            has_conflict = true;
            let detail = ConflictDetail {
                reason: format!(
                    "model_id '{model_id}' collides with existing alias '{model_id}' -> '{existing_target}'"
                ),
                competing_sources: source_urls.clone(),
            };
            conflicts.push(FieldConflict {
                field_id: "aliases".to_string(),
                detail,
                competing_values: vec![
                    serde_json::Value::String(existing_target.clone()),
                    serde_json::Value::String(model_id.clone()),
                ],
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: Some("aliases".to_string()),
                summary: format!(
                    "model_id '{model_id}' shadows existing alias pointing to '{existing_target}'"
                ),
                protected_catalog_value: Some(existing_target.clone()),
                observed_value: Some(model_id.clone()),
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
        }

        // Unsupported capabilities declared on bundles (deduplicated per field).
        let mut unsupported_seen: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
        for b in &group_bundles {
            for (cap, reason) in &b.unsupported_fields {
                let entry = unsupported_seen
                    .entry(cap.as_str().to_string())
                    .or_insert_with(|| (reason.clone(), BTreeSet::new()));
                entry.1.insert(b.source_url.clone());
            }
        }
        for (cap_name, (reason, urls)) in unsupported_seen {
            findings.push(DriftFinding {
                kind: DriftKind::Unsupported,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: Some(cap_name),
                summary: reason,
                protected_catalog_value: None,
                observed_value: None,
                source_urls: urls.into_iter().collect(),
                requires_human_review: false,
            });
        }

        // --- Reconcile scalar fields ---
        let display_name = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "display_name",
            |b| b.display_name.as_ref(),
            normalize_non_empty_string,
            catalog_entry.and_then(|e| non_empty_str(e.display_name.as_deref())),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let model_family = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "model_family",
            |b| b.model_family.as_ref(),
            normalize_non_empty_string,
            catalog_entry.and_then(|e| non_empty_str(e.model_family.as_deref())),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let replacement = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "replacement",
            |b| b.replacement.as_ref(),
            normalize_non_empty_string,
            catalog_entry.and_then(|e| non_empty_str(e.replacement.as_deref())),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::LifecycleChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let context_window = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "context_window",
            |b| b.context_window.as_ref(),
            normalize_positive_u64,
            catalog_entry.and_then(|e| e.context_window.filter(|v| *v > 0)),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let max_output_tokens = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "max_output_tokens",
            |b| b.max_output_tokens.as_ref(),
            normalize_positive_u64,
            catalog_entry.and_then(|e| e.max_output_tokens.filter(|v| *v > 0)),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let catalog_lifecycle = catalog_entry.and_then(|e| parse_catalog_lifecycle(&e.status));
        let observed_lifecycle = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "lifecycle_status",
            |b| b.lifecycle_status.as_ref(),
            normalize_lifecycle,
            catalog_lifecycle,
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::LifecycleChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        // Guardrail: never allow retirement from failed/partial/blocked/stale sources.
        let lifecycle_status = match observed_lifecycle {
            Some(ObservedLifecycle::Retired)
                if !catalog_exists && incomplete_providers.contains(&provider) =>
            {
                warnings_set.insert(format!(
                    "provider '{provider}' had incomplete/stale sources; refusing inferred retirement for '{model_id}'"
                ));
                findings.push(DriftFinding {
                    kind: DriftKind::Unverified,
                    provider: provider.clone(),
                    model_id: Some(model_id.clone()),
                    field_id: Some("lifecycle_status".to_string()),
                    summary: "retired lifecycle observation from incomplete/stale provider run held as unknown".to_string(),
                    protected_catalog_value: None,
                    observed_value: Some("retired".to_string()),
                    source_urls: source_urls.clone(),
                    requires_human_review: true,
                });
                ObservedLifecycle::Unknown
            }
            Some(ObservedLifecycle::Retired)
                if catalog_exists
                    && group_bundles.iter().any(|b| {
                        b.lifecycle_status.as_ref().is_some_and(|f| {
                            matches!(f.state, FieldState::Known(ObservedLifecycle::Retired))
                        }) && non_complete_sources
                            .contains_key(&(b.provider.as_str(), b.source_id.as_str()))
                    }) =>
            {
                warnings_set.insert(format!(
                    "refusing automatic lifecycle retirement for '{provider}/{model_id}' from non-complete source"
                ));
                catalog_lifecycle.unwrap_or(ObservedLifecycle::Unknown)
            }
            Some(status) => status,
            None => ObservedLifecycle::Unknown,
        };

        let release_date = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "release_date",
            |b| b.release_date.as_ref(),
            normalize_non_empty_string,
            catalog_entry.and_then(|e| non_empty_str(e.release_date.as_deref())),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let deprecation_date = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "deprecation_date",
            |b| b.deprecation_date.as_ref(),
            normalize_non_empty_string,
            catalog_entry.and_then(|e| non_empty_str(e.deprecation_date.as_deref())),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::LifecycleChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let sunset_date = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "sunset_date",
            |b| b.sunset_date.as_ref(),
            normalize_non_empty_string,
            catalog_entry.and_then(|e| non_empty_str(e.sunset_date.as_deref())),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::LifecycleChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let modalities = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "modalities",
            |b| b.modalities.as_ref(),
            normalize_modalities,
            catalog_entry
                .and_then(|e| e.modalities.as_ref())
                .map(normalize_modalities_ref),
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let catalog_parameters = catalog_entry
            .filter(|e| {
                !matches!(
                    e.parameters_state.as_deref().map(str::trim),
                    Some("unknown" | "not_applicable")
                )
            })
            .and_then(|e| e.parameters.as_ref())
            .map(normalize_parameters_ref);
        let parameters = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "parameters",
            |b| b.parameters.as_ref(),
            normalize_parameters,
            catalog_parameters,
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let catalog_endpoint = catalog_entry
            .and_then(|e| non_empty_str(e.endpoint_family.as_deref()).filter(|v| v != "unknown"));
        let mut endpoint_family = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "endpoint_family",
            |b| b.endpoint_family.as_ref(),
            normalize_endpoint_family,
            catalog_endpoint,
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let catalog_supported_endpoints = catalog_entry
            .and_then(|e| e.supported_endpoint_families.as_ref())
            .and_then(|v| normalize_endpoint_family_list(v.clone()));
        let mut supported_endpoint_families = reconcile_scalar(
            &group_bundles,
            &receipt_ref_for,
            "supported_endpoint_families",
            |b| b.supported_endpoint_families.as_ref(),
            normalize_endpoint_family_list,
            catalog_supported_endpoints,
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            DriftKind::ModelChanged,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        )
        .unwrap_or_default();

        let catalog_decision_api = catalog_entry
            .and_then(|e| e.decision_api.as_ref())
            .and_then(|v| serde_json::from_value::<ObservedDecisionApi>(v.clone()).ok())
            .and_then(normalize_decision_api);
        let mut decision_api = reconcile_decision_api(
            &group_bundles,
            &receipt_ref_for,
            catalog_decision_api,
            catalog_exists,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        let claims_decisions = endpoint_family.as_deref() == Some("decisions")
            || supported_endpoint_families
                .iter()
                .any(|ef| ef == "decisions");
        let verified_native_decision = decision_api.as_ref().is_some_and(|d| d.native);

        if claims_decisions && !verified_native_decision {
            if endpoint_family.as_deref() == Some("decisions") {
                endpoint_family = None;
            }
            supported_endpoint_families.retain(|ef| ef != "decisions");
            let msg = format!(
                "candidate '{provider}/{model_id}' claimed 'decisions' endpoint capability without verified decision_api.native == true; failed closed"
            );
            warnings_set.insert(msg.clone());
            findings.push(DriftFinding {
                kind: DriftKind::Unsupported,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: Some("decision_api".to_string()),
                summary: msg,
                protected_catalog_value: None,
                observed_value: None,
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
        } else if verified_native_decision && !claims_decisions {
            decision_api = None;
            let msg = format!(
                "candidate '{provider}/{model_id}' declared decision_api.native == true without 'decisions' endpoint family evidence; failed closed"
            );
            warnings_set.insert(msg.clone());
            findings.push(DriftFinding {
                kind: DriftKind::Unsupported,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: Some("decision_api".to_string()),
                summary: msg,
                protected_catalog_value: None,
                observed_value: None,
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
        }

        // Creator attribution checks (BE-16 creator eligibility).
        reconcile_creator_attribution(
            &group_bundles,
            &receipt_ref_for,
            &provider,
            &model_id,
            &mut model_evidence,
            &mut conflicts,
            &mut findings,
            &mut warnings_set,
            &mut has_conflict,
        );

        // Aliases reconciliation.
        let aliases = reconcile_aliases(
            &group_bundles,
            &receipt_ref_for,
            snapshot,
            &proposed_new_alias_targets,
            &provider,
            &model_id,
            &mut model_evidence,
            &mut conflicts,
            &mut findings,
            &mut has_conflict,
        );

        // Capabilities reconciliation.
        let capabilities = reconcile_capabilities(
            &group_bundles,
            &receipt_ref_for,
            catalog_entry,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        // Pricing reconciliation using BE-10 `pricing_contract`.
        let (pricing_offers, pricing_comparisons) = reconcile_pricing(
            &group_bundles,
            &receipt_ref_for,
            catalog_entry,
            catalog_official,
            catalog_verified_at.as_deref(),
            &provider,
            &model_id,
            &source_urls,
            &mut model_evidence,
            &mut conflicts,
            &mut protected_fields,
            &mut findings,
            &mut has_conflict,
        );

        // Surface unverified confidence when an observation uses legacy/unknown confidence for
        // a new model or unverified change.
        if !catalog_exists
            && group_bundles
                .iter()
                .all(|b| b.source_kind == crate::sources::SourceKind::LegacySpider)
        {
            findings.push(DriftFinding {
                kind: DriftKind::Unverified,
                provider: provider.clone(),
                model_id: Some(model_id.clone()),
                field_id: None,
                summary: format!(
                    "candidate '{provider}/{model_id}' discovered only via legacy_spider with unknown confidence"
                ),
                protected_catalog_value: None,
                observed_value: None,
                source_urls: source_urls.clone(),
                requires_human_review: true,
            });
        }

        let verification_status = if has_conflict {
            VerificationStatus::Conflicting
        } else if catalog_official && catalog_verified_at.is_some() {
            VerificationStatus::CatalogVerified
        } else {
            VerificationStatus::UnverifiedCandidate
        };

        all_evidence.extend(model_evidence);

        candidates.push(ReconciledCandidate {
            provider,
            model_id,
            catalog_exists,
            catalog_official,
            verification_status,
            display_name,
            model_family,
            aliases,
            replacement,
            context_window,
            max_output_tokens,
            lifecycle_status,
            release_date,
            deprecation_date,
            sunset_date,
            modalities,
            capabilities,
            parameters,
            endpoint_family,
            supported_endpoint_families,
            decision_api,
            pricing_offers,
            pricing_comparisons,
            verified_at: catalog_verified_at,
            source_urls,
            conflicts,
            protected_fields: protected_fields.into_iter().collect(),
        });
    }

    // Deterministic ordering across all output collections.
    all_evidence.sort_by(|a, b| {
        (
            &a.provider,
            &a.model_id,
            &a.field_id,
            &a.source_id,
            &a.source_url,
            &a.retrieved_at,
        )
            .cmp(&(
                &b.provider,
                &b.model_id,
                &b.field_id,
                &b.source_id,
                &b.source_url,
                &b.retrieved_at,
            ))
    });

    findings.sort_by(|a, b| {
        (
            a.kind,
            &a.provider,
            &a.model_id,
            &a.field_id,
            &a.summary,
            &a.observed_value,
        )
            .cmp(&(
                b.kind,
                &b.provider,
                &b.model_id,
                &b.field_id,
                &b.summary,
                &b.observed_value,
            ))
    });
    findings.dedup();

    ReconciliationResult {
        candidates,
        field_evidence: all_evidence,
        findings,
        warnings: warnings_set.into_iter().collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn reconcile_scalar<'a, T, FGet, FNorm, R>(
    bundles: &[&'a ModelObservationBundle],
    receipt_ref_for: &R,
    field_id: &str,
    get_field: FGet,
    normalize: FNorm,
    catalog_value: Option<T>,
    catalog_exists: bool,
    catalog_official: bool,
    catalog_verified_at: Option<&str>,
    provider: &str,
    model_id: &str,
    drift_kind: DriftKind,
    out_evidence: &mut Vec<FieldEvidence>,
    conflicts: &mut Vec<FieldConflict>,
    protected_fields: &mut BTreeSet<String>,
    findings: &mut Vec<DriftFinding>,
    has_conflict: &mut bool,
) -> Option<T>
where
    T: Clone + PartialEq + Serialize + std::fmt::Debug + 'a,
    FGet: Fn(&'a ModelObservationBundle) -> Option<&'a ObservedField<T>>,
    FNorm: Fn(T) -> Option<T>,
    R: Fn(&ModelObservationBundle, &str) -> Option<String>,
{
    let mut local_evidence: Vec<FieldEvidence> = Vec::new();
    let mut is_known_flags: Vec<bool> = Vec::new();
    let mut distinct_values: Vec<(T, BTreeSet<String>)> = Vec::new();

    for bundle in bundles {
        let Some(field) = get_field(bundle) else {
            continue;
        };
        let receipt_ref = receipt_ref_for(bundle, &field.source_url);
        let ev = make_field_evidence(bundle, field_id, field, receipt_ref.as_deref(), None);
        let ev_idx = local_evidence.len();
        local_evidence.push(ev);
        is_known_flags.push(false);

        match &field.state {
            FieldState::Known(raw_val) => {
                if let Some(norm) = normalize(raw_val.clone()) {
                    is_known_flags[ev_idx] = true;
                    if let Some((_, sources)) = distinct_values
                        .iter_mut()
                        .find(|(existing, _)| *existing == norm)
                    {
                        sources.insert(format_source_tag(field));
                    } else {
                        let mut set = BTreeSet::new();
                        set.insert(format_source_tag(field));
                        distinct_values.push((norm, set));
                    }
                } else {
                    local_evidence[ev_idx].normalized_value = serde_json::json!({
                        "state": "unknown",
                        "unsupported_reason": "empty or zero value normalized as unknown",
                    });
                }
            }
            FieldState::Unknown => {
                if let Some(reason) = &field.unsupported_reason {
                    findings.push(DriftFinding {
                        kind: DriftKind::Unsupported,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some(field_id.to_string()),
                        summary: reason.clone(),
                        protected_catalog_value: None,
                        observed_value: None,
                        source_urls: vec![field.source_url.clone()],
                        requires_human_review: false,
                    });
                }
            }
            FieldState::NotApplicable => {}
        }
    }

    if distinct_values.len() > 1 {
        *has_conflict = true;
        let competing_sources: Vec<String> = distinct_values
            .iter()
            .flat_map(|(_, srcs)| srcs.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let competing_values: Vec<serde_json::Value> = distinct_values
            .iter()
            .map(|(v, _)| serde_json::to_value(v).unwrap_or(serde_json::Value::Null))
            .collect();
        let urls: Vec<String> = local_evidence
            .iter()
            .map(|e| e.source_url.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let detail = ConflictDetail {
            reason: format!("contradictory observations for '{field_id}' across sources"),
            competing_sources: competing_sources.clone(),
        };
        for ev in &mut local_evidence {
            ev.verification_status = VerificationStatus::Conflicting;
            ev.conflict = Some(detail.clone());
            ev.verified_at = None;
        }
        conflicts.push(FieldConflict {
            field_id: field_id.to_string(),
            detail,
            competing_values: competing_values.clone(),
        });
        findings.push(DriftFinding {
            kind: DriftKind::Conflict,
            provider: provider.to_string(),
            model_id: Some(model_id.to_string()),
            field_id: Some(field_id.to_string()),
            summary: format!(
                "conflicting observations for '{field_id}': {}",
                competing_values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" vs ")
            ),
            protected_catalog_value: catalog_value.as_ref().map(format_json_compact),
            observed_value: Some(
                competing_values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" | "),
            ),
            source_urls: urls,
            requires_human_review: true,
        });
        out_evidence.extend(local_evidence);
        if catalog_value.is_some() {
            protected_fields.insert(field_id.to_string());
        }
        return catalog_value;
    }

    let agreed = distinct_values.into_iter().next().map(|(v, _)| v);
    let result = match (catalog_value, agreed) {
        (Some(cat), None) => {
            // Never erase existing catalog field when sources omit it.
            Some(cat)
        }
        (Some(cat), Some(obs)) if cat == obs => {
            if catalog_official && let Some(v_at) = catalog_verified_at {
                for (ev, is_known) in local_evidence.iter_mut().zip(is_known_flags.iter()) {
                    if *is_known {
                        ev.verification_status = VerificationStatus::CatalogVerified;
                        ev.verified_at = Some(v_at.to_string());
                    }
                }
            }
            Some(cat)
        }
        (Some(cat), Some(obs)) => {
            // Existing non-null or official catalog field is protected.
            protected_fields.insert(field_id.to_string());
            let urls: Vec<String> = local_evidence
                .iter()
                .map(|e| e.source_url.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            findings.push(DriftFinding {
                kind: drift_kind,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some(field_id.to_string()),
                summary: format!("observed '{field_id}' differs from protected catalog value"),
                protected_catalog_value: Some(format_json_compact(&cat)),
                observed_value: Some(format_json_compact(&obs)),
                source_urls: urls,
                requires_human_review: true,
            });
            Some(cat)
        }
        (None, Some(obs)) => {
            // If catalog entry exists without this field, surface ModelChanged/LifecycleChanged.
            // (For brand new models, NewModel already summarizes the candidate.)
            if catalog_exists {
                let urls: Vec<String> = local_evidence
                    .iter()
                    .map(|e| e.source_url.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                findings.push(DriftFinding {
                    kind: drift_kind,
                    provider: provider.to_string(),
                    model_id: Some(model_id.to_string()),
                    field_id: Some(field_id.to_string()),
                    summary: format!("observed '{field_id}' where catalog value is absent"),
                    protected_catalog_value: None,
                    observed_value: Some(format_json_compact(&obs)),
                    source_urls: urls,
                    requires_human_review: catalog_official,
                });
            }
            Some(obs)
        }
        (None, None) => None,
    };

    out_evidence.extend(local_evidence);
    result
}

struct DecisionApiObs {
    ev_idx: usize,
    value: ObservedDecisionApi,
    source_tag: String,
    source_url: String,
}

struct DecisionReconcileCtx<'a> {
    catalog_exists: bool,
    catalog_has_decision_api: bool,
    catalog_official: bool,
    provider: &'a str,
    model_id: &'a str,
    local_evidence: &'a mut [FieldEvidence],
    conflicts: &'a mut Vec<FieldConflict>,
    protected_fields: &'a mut BTreeSet<String>,
    findings: &'a mut Vec<DriftFinding>,
    has_conflict: &'a mut bool,
    sub_conflict: bool,
    all_agree_with_catalog: bool,
}

fn mark_decision_evidence_conflicting(
    local_evidence: &mut [FieldEvidence],
    ev_indices: &[usize],
    detail: &ConflictDetail,
) {
    for &idx in ev_indices {
        local_evidence[idx].verification_status = VerificationStatus::Conflicting;
        local_evidence[idx].verified_at = None;
        if local_evidence[idx].conflict.is_none() {
            local_evidence[idx].conflict = Some(detail.clone());
        }
    }
}

fn reconcile_decision_optional_scalar<T, F>(
    ctx: &mut DecisionReconcileCtx<'_>,
    known_obs: &[DecisionApiObs],
    sub_field: &str,
    extract: F,
    catalog_val: Option<T>,
) -> Option<T>
where
    T: Clone + PartialEq + Serialize,
    F: Fn(&ObservedDecisionApi) -> Option<T>,
{
    struct Group<V> {
        value: V,
        sources: BTreeSet<String>,
        urls: BTreeSet<String>,
        ev_indices: Vec<usize>,
    }

    let mut groups: Vec<Group<T>> = Vec::new();
    for item in known_obs {
        let Some(val) = extract(&item.value) else {
            continue;
        };
        if let Some(g) = groups.iter_mut().find(|g| g.value == val) {
            g.sources.insert(item.source_tag.clone());
            g.urls.insert(item.source_url.clone());
            g.ev_indices.push(item.ev_idx);
        } else {
            let mut sources = BTreeSet::new();
            sources.insert(item.source_tag.clone());
            let mut urls = BTreeSet::new();
            urls.insert(item.source_url.clone());
            groups.push(Group {
                value: val,
                sources,
                urls,
                ev_indices: vec![item.ev_idx],
            });
        }
    }

    if groups.len() > 1 {
        *ctx.has_conflict = true;
        ctx.sub_conflict = true;
        ctx.all_agree_with_catalog = false;
        let competing_sources: Vec<String> = groups
            .iter()
            .flat_map(|g| g.sources.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let competing_values: Vec<serde_json::Value> = groups
            .iter()
            .map(|g| serde_json::to_value(&g.value).unwrap_or(serde_json::Value::Null))
            .collect();
        let urls: Vec<String> = groups
            .iter()
            .flat_map(|g| g.urls.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let all_ev_indices: Vec<usize> = groups
            .iter()
            .flat_map(|g| g.ev_indices.iter().copied())
            .collect();
        let detail = ConflictDetail {
            reason: format!(
                "contradictory observations for 'decision_api.{sub_field}' across sources"
            ),
            competing_sources,
        };
        mark_decision_evidence_conflicting(ctx.local_evidence, &all_ev_indices, &detail);
        ctx.conflicts.push(FieldConflict {
            field_id: "decision_api".to_string(),
            detail,
            competing_values: competing_values.clone(),
        });
        ctx.findings.push(DriftFinding {
            kind: DriftKind::Conflict,
            provider: ctx.provider.to_string(),
            model_id: Some(ctx.model_id.to_string()),
            field_id: Some("decision_api".to_string()),
            summary: format!(
                "conflicting observations for 'decision_api.{sub_field}': {}",
                competing_values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" vs ")
            ),
            protected_catalog_value: catalog_val.as_ref().map(format_json_compact),
            observed_value: Some(
                competing_values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" | "),
            ),
            source_urls: urls,
            requires_human_review: true,
        });
        if catalog_val.is_some() {
            ctx.protected_fields.insert("decision_api".to_string());
        }
        return catalog_val;
    }

    let agreed = groups.into_iter().next();
    match (catalog_val, agreed) {
        (Some(cat), None) => Some(cat),
        (Some(cat), Some(obs)) if cat == obs.value => Some(cat),
        (Some(cat), Some(obs)) => {
            ctx.all_agree_with_catalog = false;
            ctx.protected_fields.insert("decision_api".to_string());
            ctx.findings.push(DriftFinding {
                kind: DriftKind::ModelChanged,
                provider: ctx.provider.to_string(),
                model_id: Some(ctx.model_id.to_string()),
                field_id: Some("decision_api".to_string()),
                summary: format!(
                    "observed 'decision_api.{sub_field}' differs from protected catalog value"
                ),
                protected_catalog_value: Some(format_json_compact(&cat)),
                observed_value: Some(format_json_compact(&obs.value)),
                source_urls: obs.urls.into_iter().collect(),
                requires_human_review: true,
            });
            Some(cat)
        }
        (None, Some(obs)) => {
            if ctx.catalog_exists {
                ctx.all_agree_with_catalog = false;
                if ctx.catalog_has_decision_api {
                    ctx.findings.push(DriftFinding {
                        kind: DriftKind::ModelChanged,
                        provider: ctx.provider.to_string(),
                        model_id: Some(ctx.model_id.to_string()),
                        field_id: Some("decision_api".to_string()),
                        summary: format!(
                            "observed 'decision_api.{sub_field}' where catalog value is absent"
                        ),
                        protected_catalog_value: None,
                        observed_value: Some(format_json_compact(&obs.value)),
                        source_urls: obs.urls.into_iter().collect(),
                        requires_human_review: ctx.catalog_official,
                    });
                }
            }
            Some(obs.value)
        }
        (None, None) => None,
    }
}

fn reconcile_decision_set<F>(
    ctx: &mut DecisionReconcileCtx<'_>,
    known_obs: &[DecisionApiObs],
    sub_field: &str,
    extract: F,
    catalog_list: Vec<String>,
) -> Vec<String>
where
    F: Fn(&ObservedDecisionApi) -> &[String],
{
    let mut obs_set: BTreeSet<String> = BTreeSet::new();
    let mut urls: BTreeSet<String> = BTreeSet::new();
    for item in known_obs {
        let slice = extract(&item.value);
        if !slice.is_empty() {
            urls.insert(item.source_url.clone());
            for v in slice {
                obs_set.insert(v.clone());
            }
        }
    }
    let cat_set: BTreeSet<String> = catalog_list.into_iter().collect();
    if obs_set.is_empty() {
        return cat_set.into_iter().collect();
    }
    let obs_vec: Vec<String> = obs_set.iter().cloned().collect();
    let cat_vec: Vec<String> = cat_set.iter().cloned().collect();
    if cat_set.is_empty() {
        if ctx.catalog_exists {
            ctx.all_agree_with_catalog = false;
            if ctx.catalog_has_decision_api {
                ctx.findings.push(DriftFinding {
                    kind: DriftKind::ModelChanged,
                    provider: ctx.provider.to_string(),
                    model_id: Some(ctx.model_id.to_string()),
                    field_id: Some("decision_api".to_string()),
                    summary: format!(
                        "observed 'decision_api.{sub_field}' where catalog value is absent"
                    ),
                    protected_catalog_value: None,
                    observed_value: Some(format_json_compact(&obs_vec)),
                    source_urls: urls.into_iter().collect(),
                    requires_human_review: ctx.catalog_official,
                });
            }
        }
        return obs_vec;
    }
    if obs_set == cat_set {
        return cat_vec;
    }
    ctx.all_agree_with_catalog = false;
    ctx.protected_fields.insert("decision_api".to_string());
    ctx.findings.push(DriftFinding {
        kind: DriftKind::ModelChanged,
        provider: ctx.provider.to_string(),
        model_id: Some(ctx.model_id.to_string()),
        field_id: Some("decision_api".to_string()),
        summary: format!(
            "observed 'decision_api.{sub_field}' differs from protected catalog value"
        ),
        protected_catalog_value: Some(format_json_compact(&cat_vec)),
        observed_value: Some(format_json_compact(&obs_vec)),
        source_urls: urls.into_iter().collect(),
        requires_human_review: true,
    });
    cat_vec
}

#[allow(clippy::too_many_arguments)]
fn reconcile_decision_api<R>(
    bundles: &[&ModelObservationBundle],
    receipt_ref_for: &R,
    catalog_decision_api: Option<ObservedDecisionApi>,
    catalog_exists: bool,
    catalog_official: bool,
    catalog_verified_at: Option<&str>,
    provider: &str,
    model_id: &str,
    out_evidence: &mut Vec<FieldEvidence>,
    conflicts: &mut Vec<FieldConflict>,
    protected_fields: &mut BTreeSet<String>,
    findings: &mut Vec<DriftFinding>,
    has_conflict: &mut bool,
) -> Option<ObservedDecisionApi>
where
    R: Fn(&ModelObservationBundle, &str) -> Option<String>,
{
    let mut local_evidence: Vec<FieldEvidence> = Vec::new();
    let mut known_obs: Vec<DecisionApiObs> = Vec::new();

    for bundle in bundles {
        let Some(field) = &bundle.decision_api else {
            continue;
        };
        let receipt_ref = receipt_ref_for(bundle, &field.source_url);
        let ev = make_field_evidence(bundle, "decision_api", field, receipt_ref.as_deref(), None);
        let ev_idx = local_evidence.len();
        local_evidence.push(ev);

        match &field.state {
            FieldState::Known(raw) => {
                if let Some(norm) = normalize_decision_api(raw.clone()) {
                    known_obs.push(DecisionApiObs {
                        ev_idx,
                        value: norm,
                        source_tag: format_source_tag(field),
                        source_url: field.source_url.clone(),
                    });
                } else {
                    local_evidence[ev_idx].normalized_value = serde_json::json!({
                        "state": "unknown",
                        "unsupported_reason": "empty or invalid decision_api normalized as unknown",
                    });
                }
            }
            FieldState::Unknown => {
                if let Some(reason) = &field.unsupported_reason {
                    findings.push(DriftFinding {
                        kind: DriftKind::Unsupported,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("decision_api".to_string()),
                        summary: reason.clone(),
                        protected_catalog_value: None,
                        observed_value: None,
                        source_urls: vec![field.source_url.clone()],
                        requires_human_review: false,
                    });
                }
            }
            FieldState::NotApplicable => {}
        }
    }

    if known_obs.is_empty() {
        out_evidence.extend(local_evidence);
        return catalog_decision_api;
    }

    let catalog_has_decision_api = catalog_decision_api.is_some();
    let mut ctx = DecisionReconcileCtx {
        catalog_exists,
        catalog_has_decision_api,
        catalog_official,
        provider,
        model_id,
        local_evidence: &mut local_evidence,
        conflicts,
        protected_fields,
        findings,
        has_conflict,
        sub_conflict: false,
        all_agree_with_catalog: true,
    };

    #[derive(Default)]
    struct DecisionNativeGroup {
        sources: BTreeSet<String>,
        urls: BTreeSet<String>,
        ev_indices: Vec<usize>,
    }

    let mut native_groups: BTreeMap<bool, DecisionNativeGroup> = BTreeMap::new();
    for item in &known_obs {
        let entry = native_groups.entry(item.value.native).or_default();
        entry.sources.insert(item.source_tag.clone());
        entry.urls.insert(item.source_url.clone());
        entry.ev_indices.push(item.ev_idx);
    }

    let mut native_conflicted_without_catalog = false;
    let native = if native_groups.len() > 1 {
        *ctx.has_conflict = true;
        ctx.sub_conflict = true;
        ctx.all_agree_with_catalog = false;
        let competing_sources: Vec<String> = native_groups
            .values()
            .flat_map(|group| group.sources.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let competing_values: Vec<serde_json::Value> = native_groups
            .keys()
            .map(|&v| serde_json::Value::Bool(v))
            .collect();
        let urls: Vec<String> = native_groups
            .values()
            .flat_map(|group| group.urls.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let all_ev_indices: Vec<usize> = native_groups
            .values()
            .flat_map(|group| group.ev_indices.iter().copied())
            .collect();
        let detail = ConflictDetail {
            reason: "contradictory observations for 'decision_api.native' across sources"
                .to_string(),
            competing_sources,
        };
        mark_decision_evidence_conflicting(ctx.local_evidence, &all_ev_indices, &detail);
        ctx.conflicts.push(FieldConflict {
            field_id: "decision_api".to_string(),
            detail,
            competing_values,
        });
        ctx.findings.push(DriftFinding {
            kind: DriftKind::Conflict,
            provider: provider.to_string(),
            model_id: Some(model_id.to_string()),
            field_id: Some("decision_api".to_string()),
            summary: "conflicting observations for 'decision_api.native': false vs true"
                .to_string(),
            protected_catalog_value: catalog_decision_api.as_ref().map(|c| c.native.to_string()),
            observed_value: Some("false | true".to_string()),
            source_urls: urls,
            requires_human_review: true,
        });
        if let Some(cat) = &catalog_decision_api {
            ctx.protected_fields.insert("decision_api".to_string());
            cat.native
        } else {
            native_conflicted_without_catalog = true;
            false
        }
    } else {
        let (&obs_native, group) = native_groups.iter().next().unwrap();
        let urls = &group.urls;
        if let Some(cat) = &catalog_decision_api {
            if cat.native != obs_native {
                ctx.all_agree_with_catalog = false;
                ctx.protected_fields.insert("decision_api".to_string());
                ctx.findings.push(DriftFinding {
                    kind: DriftKind::ModelChanged,
                    provider: provider.to_string(),
                    model_id: Some(model_id.to_string()),
                    field_id: Some("decision_api".to_string()),
                    summary: "observed 'decision_api.native' differs from protected catalog value"
                        .to_string(),
                    protected_catalog_value: Some(cat.native.to_string()),
                    observed_value: Some(obs_native.to_string()),
                    source_urls: urls.iter().cloned().collect(),
                    requires_human_review: true,
                });
            }
            cat.native
        } else {
            if ctx.catalog_exists {
                ctx.all_agree_with_catalog = false;
            }
            obs_native
        }
    };

    let cat = catalog_decision_api.as_ref();
    let native_name = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "native_name",
        |d| d.native_name.clone(),
        cat.and_then(|c| c.native_name.clone()),
    );
    let availability = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "availability",
        |d| d.availability.clone(),
        cat.and_then(|c| c.availability.clone()),
    );
    let max_questions_per_request = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "max_questions_per_request",
        |d| d.max_questions_per_request,
        cat.and_then(|c| c.max_questions_per_request),
    );
    let context_window = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "context_window",
        |d| d.context_window,
        cat.and_then(|c| c.context_window),
    );
    let probabilities_supported = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "probabilities_supported",
        |d| d.probabilities_supported,
        cat.and_then(|c| c.probabilities_supported),
    );
    let confidence_semantics = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "confidence_semantics",
        |d| d.confidence_semantics.clone(),
        cat.and_then(|c| c.confidence_semantics.clone()),
    );
    let base_model_lineage = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "base_model_lineage",
        |d| d.base_model_lineage.clone(),
        cat.and_then(|c| c.base_model_lineage.clone()),
    );
    let notes = reconcile_decision_optional_scalar(
        &mut ctx,
        &known_obs,
        "notes",
        |d| d.notes.clone(),
        cat.and_then(|c| c.notes.clone()),
    );

    let endpoints = reconcile_decision_set(
        &mut ctx,
        &known_obs,
        "endpoints",
        |d| d.endpoints.as_slice(),
        cat.map(|c| c.endpoints.clone()).unwrap_or_default(),
    );
    let primitives = reconcile_decision_set(
        &mut ctx,
        &known_obs,
        "primitives",
        |d| d.primitives.as_slice(),
        cat.map(|c| c.primitives.clone()).unwrap_or_default(),
    );
    let supported_mods_vec = reconcile_decision_set(
        &mut ctx,
        &known_obs,
        "supported_input_modalities",
        |d| d.supported_input_modalities.as_deref().unwrap_or(&[]),
        cat.and_then(|c| c.supported_input_modalities.clone())
            .unwrap_or_default(),
    );
    let supported_input_modalities = if supported_mods_vec.is_empty() {
        None
    } else {
        Some(supported_mods_vec)
    };

    let result = if native_conflicted_without_catalog {
        None
    } else {
        let merged = ObservedDecisionApi {
            native,
            native_name,
            endpoints,
            availability,
            primitives,
            supported_input_modalities,
            max_questions_per_request,
            context_window,
            probabilities_supported,
            confidence_semantics,
            base_model_lineage,
            notes,
        };
        if ctx.catalog_exists && !ctx.catalog_has_decision_api && !ctx.sub_conflict {
            let known_urls: Vec<String> = known_obs
                .iter()
                .map(|item| item.source_url.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            ctx.findings.push(DriftFinding {
                kind: DriftKind::ModelChanged,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some("decision_api".to_string()),
                summary: "observed 'decision_api' where catalog value is absent".to_string(),
                protected_catalog_value: None,
                observed_value: Some(format_json_compact(&merged)),
                source_urls: known_urls,
                requires_human_review: catalog_official,
            });
        }
        Some(merged)
    };

    if catalog_official
        && !ctx.sub_conflict
        && ctx.all_agree_with_catalog
        && let Some(v_at) = catalog_verified_at
    {
        for item in &known_obs {
            if ctx.local_evidence[item.ev_idx].verification_status
                == VerificationStatus::UnverifiedCandidate
            {
                ctx.local_evidence[item.ev_idx].verification_status =
                    VerificationStatus::CatalogVerified;
                ctx.local_evidence[item.ev_idx].verified_at = Some(v_at.to_string());
            }
        }
    }

    out_evidence.extend(local_evidence);
    result
}

#[allow(clippy::too_many_arguments)]
fn reconcile_creator_attribution<R>(
    bundles: &[&ModelObservationBundle],
    receipt_ref_for: &R,
    provider: &str,
    model_id: &str,
    out_evidence: &mut Vec<FieldEvidence>,
    conflicts: &mut Vec<FieldConflict>,
    findings: &mut Vec<DriftFinding>,
    warnings: &mut BTreeSet<String>,
    has_conflict: &mut bool,
) where
    R: Fn(&ModelObservationBundle, &str) -> Option<String>,
{
    let mut local_evidence = Vec::new();
    let mut distinct_creators: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for bundle in bundles {
        let Some(field) = &bundle.creator_attribution else {
            continue;
        };
        let receipt_ref = receipt_ref_for(bundle, &field.source_url);
        let mut ev = make_field_evidence(
            bundle,
            "creator_attribution",
            field,
            receipt_ref.as_deref(),
            None,
        );
        if let FieldState::Known(attr) = &field.state {
            let creator = attr.claimed_creator.trim().to_string();
            if !creator.is_empty() {
                distinct_creators
                    .entry(creator.clone())
                    .or_default()
                    .insert(format_source_tag(field));
            }
            if attr.authority == SourceAuthority::ThirdPartyHostExcluded {
                warnings.insert(format!(
                    "creator_attribution for '{provider}/{model_id}' came from third_party_host_excluded source '{}'",
                    field.source_url
                ));
                findings.push(DriftFinding {
                    kind: DriftKind::Unverified,
                    provider: provider.to_string(),
                    model_id: Some(model_id.to_string()),
                    field_id: Some("creator_attribution".to_string()),
                    summary:
                        "third-party host source cannot establish first-party creator authorship"
                            .to_string(),
                    protected_catalog_value: Some(provider.to_string()),
                    observed_value: Some(attr.claimed_creator.clone()),
                    source_urls: vec![field.source_url.clone()],
                    requires_human_review: true,
                });
            } else if !creator.is_empty() && creator != provider {
                *has_conflict = true;
                let detail = ConflictDetail {
                    reason: format!(
                        "creator_attribution claims '{creator}' while bundle provider is '{provider}'"
                    ),
                    competing_sources: vec![format_source_tag(field)],
                };
                ev.verification_status = VerificationStatus::Conflicting;
                ev.conflict = Some(detail.clone());
                conflicts.push(FieldConflict {
                    field_id: "creator_attribution".to_string(),
                    detail,
                    competing_values: vec![
                        serde_json::Value::String(provider.to_string()),
                        serde_json::Value::String(creator.clone()),
                    ],
                });
                findings.push(DriftFinding {
                    kind: DriftKind::Conflict,
                    provider: provider.to_string(),
                    model_id: Some(model_id.to_string()),
                    field_id: Some("creator_attribution".to_string()),
                    summary: format!(
                        "creator attribution mismatch: claimed='{creator}', provider='{provider}'"
                    ),
                    protected_catalog_value: Some(provider.to_string()),
                    observed_value: Some(creator),
                    source_urls: vec![field.source_url.clone()],
                    requires_human_review: true,
                });
            }
        }
        local_evidence.push(ev);
    }

    if distinct_creators.len() > 1 {
        *has_conflict = true;
        let competing_sources: Vec<String> = distinct_creators
            .values()
            .flat_map(|s| s.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let competing_values: Vec<serde_json::Value> = distinct_creators
            .keys()
            .cloned()
            .map(serde_json::Value::String)
            .collect();
        let detail = ConflictDetail {
            reason: "contradictory creator_attribution claims across sources".to_string(),
            competing_sources,
        };
        for ev in &mut local_evidence {
            ev.verification_status = VerificationStatus::Conflicting;
            ev.conflict = Some(detail.clone());
        }
        conflicts.push(FieldConflict {
            field_id: "creator_attribution".to_string(),
            detail,
            competing_values,
        });
        findings.push(DriftFinding {
            kind: DriftKind::Conflict,
            provider: provider.to_string(),
            model_id: Some(model_id.to_string()),
            field_id: Some("creator_attribution".to_string()),
            summary: format!(
                "conflicting creator attributions: {}",
                distinct_creators
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" vs ")
            ),
            protected_catalog_value: Some(provider.to_string()),
            observed_value: None,
            source_urls: local_evidence
                .iter()
                .map(|e| e.source_url.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            requires_human_review: true,
        });
    }

    out_evidence.extend(local_evidence);
}

#[allow(clippy::too_many_arguments)]
fn reconcile_aliases<R>(
    bundles: &[&ModelObservationBundle],
    receipt_ref_for: &R,
    snapshot: &CatalogSnapshot,
    proposed_new_alias_targets: &BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    provider: &str,
    model_id: &str,
    out_evidence: &mut Vec<FieldEvidence>,
    conflicts: &mut Vec<FieldConflict>,
    findings: &mut Vec<DriftFinding>,
    has_conflict: &mut bool,
) -> Vec<String>
where
    R: Fn(&ModelObservationBundle, &str) -> Option<String>,
{
    let mut valid_aliases: BTreeSet<String> = BTreeSet::new();
    let mut alias_sources: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut duplicate_alias_urls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for bundle in bundles {
        for field in &bundle.aliases {
            let receipt_ref = receipt_ref_for(bundle, &field.source_url);
            let mut ev =
                make_field_evidence(bundle, "aliases", field, receipt_ref.as_deref(), None);
            if let FieldState::Known(raw_alias) = &field.state {
                let alias = raw_alias.trim().to_string();
                if alias.is_empty() || alias == model_id {
                    out_evidence.push(ev);
                    continue;
                }
                if snapshot.models.contains_key(&alias) {
                    *has_conflict = true;
                    let detail = ConflictDetail {
                        reason: format!(
                            "observed alias '{alias}' shadows an existing canonical model id"
                        ),
                        competing_sources: vec![format_source_tag(field)],
                    };
                    ev.verification_status = VerificationStatus::Conflicting;
                    ev.conflict = Some(detail.clone());
                    conflicts.push(FieldConflict {
                        field_id: "aliases".to_string(),
                        detail,
                        competing_values: vec![serde_json::Value::String(alias.clone())],
                    });
                    findings.push(DriftFinding {
                        kind: DriftKind::Conflict,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("aliases".to_string()),
                        summary: format!(
                            "observed alias '{alias}' for '{model_id}' shadows existing model id"
                        ),
                        protected_catalog_value: Some(alias.clone()),
                        observed_value: Some(format!("{alias} -> {model_id}")),
                        source_urls: vec![field.source_url.clone()],
                        requires_human_review: true,
                    });
                } else if let Some(existing_target) = snapshot.aliases.get(&alias) {
                    if existing_target != model_id {
                        *has_conflict = true;
                        let detail = ConflictDetail {
                            reason: format!(
                                "alias '{alias}' already points to '{existing_target}', cannot rebind to '{model_id}'"
                            ),
                            competing_sources: vec![format_source_tag(field)],
                        };
                        ev.verification_status = VerificationStatus::Conflicting;
                        ev.conflict = Some(detail.clone());
                        conflicts.push(FieldConflict {
                            field_id: "aliases".to_string(),
                            detail,
                            competing_values: vec![
                                serde_json::Value::String(existing_target.clone()),
                                serde_json::Value::String(model_id.to_string()),
                            ],
                        });
                        findings.push(DriftFinding {
                            kind: DriftKind::Conflict,
                            provider: provider.to_string(),
                            model_id: Some(model_id.to_string()),
                            field_id: Some("aliases".to_string()),
                            summary: format!(
                                "alias collision for '{alias}': catalog='{existing_target}', observed='{model_id}'"
                            ),
                            protected_catalog_value: Some(existing_target.clone()),
                            observed_value: Some(model_id.to_string()),
                            source_urls: vec![field.source_url.clone()],
                            requires_human_review: true,
                        });
                    } else {
                        valid_aliases.insert(alias);
                    }
                } else if let Some(targets) = proposed_new_alias_targets.get(&alias)
                    && targets.len() > 1
                {
                    *has_conflict = true;
                    let competing_models: Vec<String> = targets.keys().cloned().collect();
                    let competing_sources: Vec<String> = targets
                        .values()
                        .flat_map(|s| s.iter().cloned())
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    let detail = ConflictDetail {
                        reason: format!(
                            "proposed new alias '{alias}' is claimed by multiple models in the same run: {}",
                            competing_models.join(", ")
                        ),
                        competing_sources,
                    };
                    ev.verification_status = VerificationStatus::Conflicting;
                    ev.conflict = Some(detail);
                    duplicate_alias_urls
                        .entry(alias)
                        .or_default()
                        .insert(field.source_url.clone());
                } else {
                    valid_aliases.insert(alias.clone());
                    alias_sources
                        .entry(alias)
                        .or_default()
                        .insert(field.source_url.clone());
                }
            }
            out_evidence.push(ev);
        }
    }

    for (alias, urls) in duplicate_alias_urls {
        if let Some(targets) = proposed_new_alias_targets.get(&alias) {
            let competing_models: Vec<String> = targets.keys().cloned().collect();
            let competing_sources: Vec<String> = targets
                .values()
                .flat_map(|s| s.iter().cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let detail = ConflictDetail {
                reason: format!(
                    "proposed new alias '{alias}' is claimed by multiple models in the same run: {}",
                    competing_models.join(", ")
                ),
                competing_sources,
            };
            conflicts.push(FieldConflict {
                field_id: "aliases".to_string(),
                detail,
                competing_values: competing_models
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some("aliases".to_string()),
                summary: format!(
                    "duplicate proposed new alias '{alias}' across multiple models in the same run: {}",
                    competing_models.join(", ")
                ),
                protected_catalog_value: None,
                observed_value: Some(format!("{alias} -> {model_id}")),
                source_urls: urls.into_iter().collect(),
                requires_human_review: true,
            });
        }
    }

    for (alias, urls) in alias_sources {
        findings.push(DriftFinding {
            kind: DriftKind::NewAlias,
            provider: provider.to_string(),
            model_id: Some(model_id.to_string()),
            field_id: Some("aliases".to_string()),
            summary: format!("new alias candidate '{alias}' -> '{model_id}'"),
            protected_catalog_value: None,
            observed_value: Some(format!("{alias} -> {model_id}")),
            source_urls: urls.into_iter().collect(),
            requires_human_review: true,
        });
    }

    valid_aliases.into_iter().collect()
}

#[allow(clippy::too_many_arguments)]
fn reconcile_capabilities<R>(
    bundles: &[&ModelObservationBundle],
    receipt_ref_for: &R,
    catalog_entry: Option<&CatalogEntry>,
    catalog_official: bool,
    catalog_verified_at: Option<&str>,
    provider: &str,
    model_id: &str,
    out_evidence: &mut Vec<FieldEvidence>,
    conflicts: &mut Vec<FieldConflict>,
    protected_fields: &mut BTreeSet<String>,
    findings: &mut Vec<DriftFinding>,
    has_conflict: &mut bool,
) -> BTreeMap<String, bool>
where
    R: Fn(&ModelObservationBundle, &str) -> Option<String>,
{
    let mut merged: BTreeMap<String, bool> = catalog_entry
        .and_then(|e| e.capabilities.clone())
        .unwrap_or_default();

    struct CapGroup {
        values: BTreeMap<bool, BTreeSet<String>>,
        evidence: Vec<FieldEvidence>,
    }

    let mut by_cap: BTreeMap<String, CapGroup> = BTreeMap::new();

    for bundle in bundles {
        for field in &bundle.capabilities {
            match &field.state {
                FieldState::Known((cap_name, supported)) => {
                    let key = cap_name.trim().to_string();
                    if key.is_empty() {
                        continue;
                    }
                    let field_id = format!("capabilities.{key}");
                    let receipt_ref = receipt_ref_for(bundle, &field.source_url);
                    let mut ev =
                        make_field_evidence(bundle, &field_id, field, receipt_ref.as_deref(), None);
                    ev.normalized_value = serde_json::Value::Bool(*supported);
                    let group = by_cap.entry(key).or_insert_with(|| CapGroup {
                        values: BTreeMap::new(),
                        evidence: Vec::new(),
                    });
                    group
                        .values
                        .entry(*supported)
                        .or_default()
                        .insert(format_source_tag(field));
                    group.evidence.push(ev);
                }
                FieldState::Unknown | FieldState::NotApplicable => {
                    let receipt_ref = receipt_ref_for(bundle, &field.source_url);
                    out_evidence.push(make_field_evidence(
                        bundle,
                        "capabilities",
                        field,
                        receipt_ref.as_deref(),
                        None,
                    ));
                }
            }
        }
    }

    for (cap_name, mut group) in by_cap {
        let field_id = format!("capabilities.{cap_name}");
        let cat_val = catalog_entry
            .and_then(|e| e.capabilities.as_ref())
            .and_then(|m| m.get(&cap_name).copied());

        if group.values.len() > 1 {
            *has_conflict = true;
            let competing_sources: Vec<String> = group
                .values
                .values()
                .flat_map(|s| s.iter().cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let detail = ConflictDetail {
                reason: format!("contradictory observations for '{field_id}'"),
                competing_sources,
            };
            for ev in &mut group.evidence {
                ev.verification_status = VerificationStatus::Conflicting;
                ev.conflict = Some(detail.clone());
                ev.verified_at = None;
            }
            conflicts.push(FieldConflict {
                field_id: field_id.clone(),
                detail,
                competing_values: vec![serde_json::json!(false), serde_json::json!(true)],
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some(field_id.clone()),
                summary: format!("conflicting observations for capability '{cap_name}'"),
                protected_catalog_value: cat_val.map(|v| v.to_string()),
                observed_value: Some("false | true".to_string()),
                source_urls: group
                    .evidence
                    .iter()
                    .map(|e| e.source_url.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
                requires_human_review: true,
            });
            if cat_val.is_some() {
                protected_fields.insert(field_id);
            }
            out_evidence.extend(group.evidence);
            continue;
        }

        if let Some((&obs_val, _)) = group.values.iter().next() {
            match cat_val {
                Some(existing) if existing == obs_val => {
                    if catalog_official && let Some(v_at) = catalog_verified_at {
                        for ev in &mut group.evidence {
                            ev.verification_status = VerificationStatus::CatalogVerified;
                            ev.verified_at = Some(v_at.to_string());
                        }
                    }
                }
                Some(existing) => {
                    protected_fields.insert(field_id.clone());
                    findings.push(DriftFinding {
                        kind: DriftKind::ModelChanged,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some(field_id),
                        summary: format!(
                            "observed capability '{cap_name}={obs_val}' differs from protected catalog value '{existing}'"
                        ),
                        protected_catalog_value: Some(existing.to_string()),
                        observed_value: Some(obs_val.to_string()),
                        source_urls: group
                            .evidence
                            .iter()
                            .map(|e| e.source_url.clone())
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect(),
                        requires_human_review: true,
                    });
                }
                None => {
                    merged.insert(cap_name.clone(), obs_val);
                    if catalog_entry.is_some() {
                        findings.push(DriftFinding {
                            kind: DriftKind::ModelChanged,
                            provider: provider.to_string(),
                            model_id: Some(model_id.to_string()),
                            field_id: Some(field_id),
                            summary: format!(
                                "observed new capability '{cap_name}={obs_val}' not present in catalog"
                            ),
                            protected_catalog_value: None,
                            observed_value: Some(obs_val.to_string()),
                            source_urls: group
                                .evidence
                                .iter()
                                .map(|e| e.source_url.clone())
                                .collect::<BTreeSet<_>>()
                                .into_iter()
                                .collect(),
                            requires_human_review: catalog_official,
                        });
                    }
                }
            }
        }

        out_evidence.extend(group.evidence);
    }

    merged
}

#[allow(clippy::too_many_arguments)]
fn reconcile_pricing<R>(
    bundles: &[&ModelObservationBundle],
    receipt_ref_for: &R,
    catalog_entry: Option<&CatalogEntry>,
    catalog_official: bool,
    catalog_verified_at: Option<&str>,
    provider: &str,
    model_id: &str,
    all_source_urls: &[String],
    out_evidence: &mut Vec<FieldEvidence>,
    conflicts: &mut Vec<FieldConflict>,
    protected_fields: &mut BTreeSet<String>,
    findings: &mut Vec<DriftFinding>,
    has_conflict: &mut bool,
) -> (Vec<PricingOffer>, Vec<OfferComparison>)
where
    R: Fn(&ModelObservationBundle, &str) -> Option<String>,
{
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct BucketKey {
        offer: OfferKey,
        direction: BillingDirection,
        modality: PricingModality,
        additive: bool,
    }

    struct ObservedEntry {
        component: ChargeComponent,
        effective_from: Option<String>,
        effective_until: Option<String>,
        confidence: Confidence,
        source_tag: String,
        source_url: String,
        retrieved_at: String,
        evidence_idx: usize,
    }

    let mut local_evidence: Vec<FieldEvidence> = Vec::new();
    let mut by_bucket: BTreeMap<BucketKey, Vec<ObservedEntry>> = BTreeMap::new();

    for bundle in bundles {
        for field in &bundle.pricing_dimensions {
            let receipt_ref = receipt_ref_for(bundle, &field.source_url);
            let meta = match &field.state {
                FieldState::Known(dim) => Some(pricing_meta(dim)),
                FieldState::Unknown | FieldState::NotApplicable => None,
            };
            let ev_idx = local_evidence.len();
            local_evidence.push(make_field_evidence(
                bundle,
                "pricing",
                field,
                receipt_ref.as_deref(),
                meta,
            ));

            match &field.state {
                FieldState::Unknown => {
                    if let Some(reason) = &field.unsupported_reason {
                        findings.push(DriftFinding {
                            kind: DriftKind::Unverified,
                            provider: provider.to_string(),
                            model_id: Some(model_id.to_string()),
                            field_id: Some("pricing".to_string()),
                            summary: reason.clone(),
                            protected_catalog_value: None,
                            observed_value: None,
                            source_urls: vec![field.source_url.clone()],
                            requires_human_review: false,
                        });
                    }
                }
                FieldState::NotApplicable => {}
                FieldState::Known(dim) => {
                    let comp = ChargeComponent {
                        meter: dim.meter.clone(),
                        direction: dim.direction,
                        modality: dim.modality,
                        state: dim.state,
                        rate: dim.rate,
                        denomination: dim.denomination.clone(),
                        scale: dim.scale.clone(),
                        qualifiers: dim.qualifiers.clone(),
                        included_allowance: None,
                        additive: true,
                        reason: field.unsupported_reason.clone(),
                    };
                    if let Err(err) = comp.validate() {
                        findings.push(DriftFinding {
                            kind: DriftKind::Unverified,
                            provider: provider.to_string(),
                            model_id: Some(model_id.to_string()),
                            field_id: Some("pricing".to_string()),
                            summary: format!("invalid pricing dimension rejected: {err}"),
                            protected_catalog_value: None,
                            observed_value: None,
                            source_urls: vec![field.source_url.clone()],
                            requires_human_review: true,
                        });
                        continue;
                    }
                    let seller_id = if dim.seller_id.trim().is_empty() {
                        provider.to_string()
                    } else {
                        dim.seller_id.clone()
                    };
                    let seller_role = dim.seller_role.unwrap_or_else(|| {
                        if seller_id == provider {
                            SellerRole::Creator
                        } else {
                            SellerRole::ThirdPartyHost
                        }
                    });
                    let offer_key = OfferKey {
                        seller_id,
                        seller_role,
                        route: dim.route.clone(),
                        operation: dim.operation.clone(),
                        billing_mode: dim.qualifiers.billing_mode,
                        effective_from: non_empty_str(dim.effective_from.as_deref()),
                        effective_until: non_empty_str(dim.effective_until.as_deref()),
                    };
                    let bucket_key = BucketKey {
                        offer: offer_key,
                        direction: comp.direction,
                        modality: comp.modality,
                        additive: comp.additive,
                    };
                    by_bucket
                        .entry(bucket_key)
                        .or_default()
                        .push(ObservedEntry {
                            component: comp,
                            effective_from: non_empty_str(dim.effective_from.as_deref()),
                            effective_until: non_empty_str(dim.effective_until.as_deref()),
                            confidence: field.confidence,
                            source_tag: format_source_tag(field),
                            source_url: field.source_url.clone(),
                            retrieved_at: field.retrieved_at.clone(),
                            evidence_idx: ev_idx,
                        });
                }
            }
        }
    }

    // Deduplicate equivalent dimensions per bucket and preserve any multi-source conflicts.
    struct DedupOffer {
        components: Vec<ChargeComponent>,
        component_evidence: Vec<Vec<usize>>,
        effective_froms: BTreeSet<Option<String>>,
        effective_untils: BTreeSet<Option<String>>,
        effective_windows: BTreeSet<(Option<String>, Option<String>)>,
        source_tags: BTreeSet<String>,
        confidences: Vec<Confidence>,
        source_urls: BTreeSet<String>,
        retrieved_at: Option<String>,
        evidence_indices: Vec<usize>,
    }

    let mut offers_map: BTreeMap<OfferKey, DedupOffer> = BTreeMap::new();

    for (bucket_key, entries) in by_bucket {
        let mut accepted: Vec<ChargeComponent> = Vec::new();
        let mut accepted_evidence: Vec<Vec<usize>> = Vec::new();
        let mut bucket_conflict: Option<String> = None;

        for entry in &entries {
            let mut matched_idx = None;
            for (idx, existing) in accepted.iter().enumerate() {
                if entry.component == *existing {
                    matched_idx = Some(idx);
                    break;
                }
                match compare_components(&entry.component, existing) {
                    PricingComparisonOutcome::EquivalentNormalizedPrice => {
                        matched_idx = Some(idx);
                        break;
                    }
                    PricingComparisonOutcome::ComparableChange {
                        old_rate,
                        new_rate,
                        unit_note,
                    } => {
                        bucket_conflict = Some(format!(
                            "competing rates for {:?}/{:?} ({unit_note}): {old_rate} vs {new_rate}",
                            entry.component.meter, entry.component.direction
                        ));
                        break;
                    }
                    PricingComparisonOutcome::UnknownState { .. }
                        if entry.component.meter == existing.meter
                            && entry.component.qualifiers == existing.qualifiers =>
                    {
                        if entry.component.state == existing.state {
                            matched_idx = Some(idx);
                        } else {
                            bucket_conflict = Some(format!(
                                "conflicting pricing states for {:?}: {:?} vs {:?}",
                                entry.component.meter, existing.state, entry.component.state
                            ));
                        }
                        break;
                    }
                    PricingComparisonOutcome::IncompatibleDimensions { .. }
                    | PricingComparisonOutcome::AmbiguousTier { .. }
                    | PricingComparisonOutcome::ConflictingSource { .. }
                    | PricingComparisonOutcome::UnknownState { .. }
                    | PricingComparisonOutcome::MissingObservation => {}
                }
            }
            if bucket_conflict.is_some() {
                break;
            }
            if let Some(idx) = matched_idx {
                accepted_evidence[idx].push(entry.evidence_idx);
            } else {
                accepted.push(entry.component.clone());
                accepted_evidence.push(vec![entry.evidence_idx]);
            }
        }

        if let Some(reason) = bucket_conflict {
            *has_conflict = true;
            let competing_sources: Vec<String> = entries
                .iter()
                .map(|e| e.source_tag.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let competing_values: Vec<serde_json::Value> = entries
                .iter()
                .map(|e| serde_json::to_value(&e.component).unwrap_or(serde_json::Value::Null))
                .collect();
            let detail = ConflictDetail {
                reason: reason.clone(),
                competing_sources,
            };
            let mut urls = BTreeSet::new();
            for e in &entries {
                urls.insert(e.source_url.clone());
                local_evidence[e.evidence_idx].verification_status =
                    VerificationStatus::Conflicting;
                local_evidence[e.evidence_idx].conflict = Some(detail.clone());
                local_evidence[e.evidence_idx].verified_at = None;
            }
            conflicts.push(FieldConflict {
                field_id: "pricing".to_string(),
                detail,
                competing_values,
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some("pricing".to_string()),
                summary: reason,
                protected_catalog_value: None,
                observed_value: None,
                source_urls: urls.into_iter().collect(),
                requires_human_review: true,
            });
            continue;
        }

        let offer_entry = offers_map
            .entry(bucket_key.offer)
            .or_insert_with(|| DedupOffer {
                components: Vec::new(),
                component_evidence: Vec::new(),
                effective_froms: BTreeSet::new(),
                effective_untils: BTreeSet::new(),
                effective_windows: BTreeSet::new(),
                source_tags: BTreeSet::new(),
                confidences: Vec::new(),
                source_urls: BTreeSet::new(),
                retrieved_at: None,
                evidence_indices: Vec::new(),
            });
        offer_entry.components.extend(accepted);
        offer_entry.component_evidence.extend(accepted_evidence);
        for e in entries {
            offer_entry.effective_froms.insert(e.effective_from.clone());
            offer_entry
                .effective_untils
                .insert(e.effective_until.clone());
            offer_entry
                .effective_windows
                .insert((e.effective_from, e.effective_until));
            offer_entry.source_tags.insert(e.source_tag);
            offer_entry.confidences.push(e.confidence);
            offer_entry.source_urls.insert(e.source_url);
            offer_entry.evidence_indices.push(e.evidence_idx);
            if offer_entry
                .retrieved_at
                .as_ref()
                .is_none_or(|prev| e.retrieved_at < *prev)
            {
                offer_entry.retrieved_at = Some(e.retrieved_at);
            }
        }
    }

    let mut observed_offers: Vec<PricingOffer> = Vec::with_capacity(offers_map.len());
    let mut offer_comp_evidence: BTreeMap<OfferKey, Vec<Vec<usize>>> = BTreeMap::new();

    for (key, dedup) in offers_map {
        if dedup.effective_froms.len() > 1 || dedup.effective_untils.len() > 1 {
            *has_conflict = true;
            let competing_sources: Vec<String> = dedup.source_tags.into_iter().collect();
            let competing_values: Vec<serde_json::Value> = dedup
                .effective_windows
                .into_iter()
                .map(|(effective_from, effective_until)| {
                    serde_json::json!({
                        "effective_from": effective_from,
                        "effective_until": effective_until,
                    })
                })
                .collect();
            let reason = format!(
                "conflicting effective date windows for offer seller='{}' (route={:?}, operation={:?})",
                key.seller_id, key.route, key.operation
            );
            let detail = ConflictDetail {
                reason: reason.clone(),
                competing_sources,
            };
            for idx in dedup.evidence_indices {
                local_evidence[idx].verification_status = VerificationStatus::Conflicting;
                local_evidence[idx].conflict = Some(detail.clone());
                local_evidence[idx].verified_at = None;
            }
            conflicts.push(FieldConflict {
                field_id: "pricing".to_string(),
                detail,
                competing_values,
            });
            findings.push(DriftFinding {
                kind: DriftKind::Conflict,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some("pricing".to_string()),
                summary: reason,
                protected_catalog_value: None,
                observed_value: None,
                source_urls: dedup.source_urls.into_iter().collect(),
                requires_human_review: true,
            });
            continue;
        }

        let effective_from = dedup.effective_froms.into_iter().next().flatten();
        let effective_until = dedup.effective_untils.into_iter().next().flatten();
        let confidence = combine_offer_confidence(&dedup.confidences);
        let source_url = if dedup.source_urls.len() == 1 {
            dedup.source_urls.iter().next().cloned()
        } else {
            None
        };
        let offer = PricingOffer {
            seller_id: key.seller_id.clone(),
            seller_role: key.seller_role,
            route: key.route.clone(),
            operation: key.operation.clone(),
            billing_mode: key.billing_mode,
            effective_from,
            effective_until,
            components: dedup
                .components
                .into_iter()
                .map(|mut component| {
                    component.qualifiers.billing_mode = None;
                    component
                })
                .collect(),
            source_url,
            source_location: None,
            observed_at: dedup.retrieved_at,
            // Never stamp last_verified from observed retrieval time.
            last_verified: None,
            confidence,
        };
        if let Err(err) = offer.validate() {
            findings.push(DriftFinding {
                kind: DriftKind::Unverified,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some("pricing".to_string()),
                summary: format!("pricing offer validation failed: {err}"),
                protected_catalog_value: None,
                observed_value: None,
                source_urls: dedup.source_urls.into_iter().collect(),
                requires_human_review: true,
            });
            continue;
        }
        observed_offers.push(offer);
        offer_comp_evidence.insert(key, dedup.component_evidence);
    }

    let Some(entry) = catalog_entry else {
        out_evidence.extend(local_evidence);
        return (observed_offers, Vec::new());
    };

    // Build catalog pricing offers or preserve unpriced/unknown semantics without false drift.
    let catalog_offers: Vec<PricingOffer> = if let Some(offers) = &entry.pricing_offers
        && !offers.is_empty()
    {
        offers.clone()
    } else {
        let eff_state = entry.effective_pricing_state();
        match eff_state {
            PricingState::Unknown | PricingState::NotPublished | PricingState::NotApplicable => {
                if !observed_offers.is_empty() {
                    findings.push(DriftFinding {
                        kind: DriftKind::Unverified,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: format!(
                            "observed pricing cannot be compared because catalog pricing_state is {:?}",
                            eff_state
                        ),
                        protected_catalog_value: Some(format!("{eff_state:?}")),
                        observed_value: None,
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                out_evidence.extend(local_evidence);
                return (observed_offers, Vec::new());
            }
            PricingState::Free if entry.pricing.is_none() => {
                let any_paid = observed_offers.iter().any(|offer| {
                    offer
                        .components
                        .iter()
                        .any(|c| c.state == ComponentState::KnownPrice)
                });
                if any_paid {
                    protected_fields.insert("pricing".to_string());
                    findings.push(DriftFinding {
                        kind: DriftKind::PricingDrift,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: "catalog pricing_state is free while source observed paid pricing"
                            .to_string(),
                        protected_catalog_value: Some("free".to_string()),
                        observed_value: Some("published".to_string()),
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                out_evidence.extend(local_evidence);
                return (observed_offers, Vec::new());
            }
            PricingState::Published | PricingState::Free => {
                let currency = entry.pricing.as_ref().and_then(|p| p.currency.as_deref());
                let components = legacy_pricing_to_components(
                    currency,
                    entry.pricing.as_ref(),
                    entry.pricing_state,
                );
                vec![PricingOffer {
                    seller_id: entry.provider.clone(),
                    seller_role: SellerRole::Creator,
                    route: None,
                    operation: None,
                    billing_mode: None,
                    effective_from: None,
                    effective_until: None,
                    components,
                    source_url: None,
                    source_location: None,
                    observed_at: None,
                    last_verified: entry.last_verified.clone(),
                    confidence: catalog_offer_confidence(&entry.confidence),
                }]
            }
        }
    };

    if observed_offers.is_empty() {
        out_evidence.extend(local_evidence);
        return (observed_offers, Vec::new());
    }

    let comparisons = compare_offer_lists(&observed_offers, &catalog_offers);
    let observed_by_key: BTreeMap<OfferKey, &PricingOffer> =
        observed_offers.iter().map(|o| (o.key(), o)).collect();
    let mut equiv_evidence_indices: Vec<usize> = Vec::new();
    let mut conflicting_evidence_indices: Vec<(usize, String)> = Vec::new();

    for comp in &comparisons {
        if let Some(offer_outcome) = &comp.offer_outcome {
            match offer_outcome {
                PricingComparisonOutcome::MissingObservation => {
                    // Never erase existing catalog pricing when omitted by a source.
                }
                PricingComparisonOutcome::ConflictingSource { reason } => {
                    *has_conflict = true;
                    if let Some(comp_evs) = offer_comp_evidence.get(&comp.key) {
                        for evs in comp_evs {
                            for &idx in evs {
                                conflicting_evidence_indices.push((idx, reason.clone()));
                            }
                        }
                    }
                    findings.push(DriftFinding {
                        kind: DriftKind::Conflict,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: reason.clone(),
                        protected_catalog_value: None,
                        observed_value: None,
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                PricingComparisonOutcome::IncompatibleDimensions { reason }
                | PricingComparisonOutcome::AmbiguousTier { reason }
                | PricingComparisonOutcome::UnknownState { reason } => {
                    findings.push(DriftFinding {
                        kind: DriftKind::Unverified,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: reason.clone(),
                        protected_catalog_value: None,
                        observed_value: None,
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                PricingComparisonOutcome::ComparableChange { .. }
                | PricingComparisonOutcome::EquivalentNormalizedPrice => {}
            }
        }

        if comp.status == OfferMatchStatus::NewObservedOffer {
            findings.push(DriftFinding {
                kind: DriftKind::PricingDrift,
                provider: provider.to_string(),
                model_id: Some(model_id.to_string()),
                field_id: Some("pricing".to_string()),
                summary: format!(
                    "new observed pricing offer for seller '{}' (route={:?}, operation={:?})",
                    comp.key.seller_id, comp.key.route, comp.key.operation
                ),
                protected_catalog_value: None,
                observed_value: Some(comp.key.seller_id.clone()),
                source_urls: all_source_urls.to_vec(),
                requires_human_review: true,
            });
        }

        let offer_is_matched_clean = comp.status == OfferMatchStatus::Matched
            && matches!(
                comp.offer_outcome,
                None | Some(PricingComparisonOutcome::EquivalentNormalizedPrice)
            );

        for c in &comp.components {
            match &c.outcome {
                PricingComparisonOutcome::EquivalentNormalizedPrice => {
                    if offer_is_matched_clean
                        && let (Some(obs_offer), Some(comp_evs)) = (
                            observed_by_key.get(&comp.key),
                            offer_comp_evidence.get(&comp.key),
                        )
                    {
                        for (obs_comp, ev_indices) in obs_offer.components.iter().zip(comp_evs) {
                            if component_matches_comparison(obs_comp, c) {
                                equiv_evidence_indices.extend(ev_indices.iter().copied());
                            }
                        }
                    }
                }
                PricingComparisonOutcome::ComparableChange {
                    old_rate,
                    new_rate,
                    unit_note,
                } => {
                    protected_fields.insert("pricing".to_string());
                    findings.push(DriftFinding {
                        kind: DriftKind::PricingDrift,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: format!(
                            "price drift on {:?}/{:?} ({unit_note}): catalog={old_rate}, observed={new_rate}",
                            c.meter, c.direction
                        ),
                        protected_catalog_value: Some(format!("{old_rate} ({unit_note})")),
                        observed_value: Some(format!("{new_rate} ({unit_note})")),
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                PricingComparisonOutcome::IncompatibleDimensions { reason }
                | PricingComparisonOutcome::AmbiguousTier { reason }
                | PricingComparisonOutcome::UnknownState { reason } => {
                    findings.push(DriftFinding {
                        kind: DriftKind::Unverified,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: reason.clone(),
                        protected_catalog_value: None,
                        observed_value: None,
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                PricingComparisonOutcome::ConflictingSource { reason } => {
                    *has_conflict = true;
                    if let (Some(obs_offer), Some(comp_evs)) = (
                        observed_by_key.get(&comp.key),
                        offer_comp_evidence.get(&comp.key),
                    ) {
                        for (obs_comp, ev_indices) in obs_offer.components.iter().zip(comp_evs) {
                            if component_matches_comparison(obs_comp, c) {
                                for &idx in ev_indices {
                                    conflicting_evidence_indices.push((idx, reason.clone()));
                                }
                            }
                        }
                    }
                    findings.push(DriftFinding {
                        kind: DriftKind::Conflict,
                        provider: provider.to_string(),
                        model_id: Some(model_id.to_string()),
                        field_id: Some("pricing".to_string()),
                        summary: reason.clone(),
                        protected_catalog_value: None,
                        observed_value: None,
                        source_urls: all_source_urls.to_vec(),
                        requires_human_review: true,
                    });
                }
                PricingComparisonOutcome::MissingObservation => {}
            }
        }
    }

    for (idx, reason) in conflicting_evidence_indices {
        local_evidence[idx].verification_status = VerificationStatus::Conflicting;
        local_evidence[idx].verified_at = None;
        if local_evidence[idx].conflict.is_none() {
            local_evidence[idx].conflict = Some(ConflictDetail {
                reason,
                competing_sources: all_source_urls.to_vec(),
            });
        }
    }

    if catalog_official
        && !*has_conflict
        && !protected_fields.contains("pricing")
        && let Some(v_at) = catalog_verified_at
    {
        for idx in equiv_evidence_indices {
            if local_evidence[idx].verification_status == VerificationStatus::UnverifiedCandidate {
                local_evidence[idx].verification_status = VerificationStatus::CatalogVerified;
                local_evidence[idx].verified_at = Some(v_at.to_string());
            }
        }
    }

    out_evidence.extend(local_evidence);
    (observed_offers, comparisons)
}

fn component_matches_comparison(obs: &ChargeComponent, comp: &ComponentComparison) -> bool {
    // Billing mode is matched by the enclosing OfferKey, not per-component qualifiers.
    obs.direction == comp.direction
        && obs.modality == comp.modality
        && obs.meter.is_compatible_with(&comp.meter)
        && obs.qualifiers.region == comp.qualifiers.region
        && obs.qualifiers.tier_name == comp.qualifiers.tier_name
        && obs.qualifiers.prompt_min_tokens == comp.qualifiers.prompt_min_tokens
        && obs.qualifiers.prompt_max_tokens == comp.qualifiers.prompt_max_tokens
        && obs.qualifiers.resolution == comp.qualifiers.resolution
        && obs.qualifiers.quality == comp.qualifiers.quality
        && obs.qualifiers.voice_tier == comp.qualifiers.voice_tier
        && obs
            .qualifiers
            .minimum_billable_quantity
            .map(|d| d.normalized())
            == comp
                .qualifiers
                .minimum_billable_quantity
                .map(|d| d.normalized())
        && obs.qualifiers.rounding_rule == comp.qualifiers.rounding_rule
        && obs.qualifiers.plan_eligibility == comp.qualifiers.plan_eligibility
}

fn make_field_evidence<T: Serialize>(
    bundle: &ModelObservationBundle,
    field_id: &str,
    field: &ObservedField<T>,
    fetch_receipt_ref: Option<&str>,
    pricing_dimension: Option<PricingDimensionMeta>,
) -> FieldEvidence {
    let normalized_value = match &field.state {
        FieldState::Known(value) => serde_json::to_value(value).unwrap_or(serde_json::Value::Null),
        FieldState::Unknown => serde_json::json!({
            "state": "unknown",
            "unsupported_reason": field.unsupported_reason,
        }),
        FieldState::NotApplicable => serde_json::json!({
            "state": "not_applicable",
            "unsupported_reason": field.unsupported_reason,
        }),
    };
    let bounded_excerpt = field
        .raw_excerpt
        .as_deref()
        .map(bound_excerpt)
        .filter(|s| !s.is_empty());

    FieldEvidence {
        provider: bundle.provider.clone(),
        model_id: bundle.model_id.clone(),
        field_id: field_id.to_string(),
        source_url: field.source_url.clone(),
        source_kind: field.source_kind,
        source_id: field.source_id.clone(),
        retrieved_at: field.retrieved_at.clone(),
        parser_id: field.parser_id.clone(),
        parser_version: field.parser_version.clone(),
        raw_excerpt: bounded_excerpt,
        normalized_value,
        confidence: field.confidence,
        verification_status: VerificationStatus::UnverifiedCandidate,
        // Never populated from retrieved_at or Confidence::Official alone.
        verified_at: None,
        fetch_receipt_ref: fetch_receipt_ref.map(ToString::to_string),
        pricing_dimension,
        conflict: None,
    }
}

fn normalize_receipt_url(url: &str) -> &str {
    let trimmed = url.trim();
    trimmed.split('#').next().unwrap_or(trimmed).trim_end()
}

fn resolve_fetch_receipt_ref(
    receipts: &[&SourceRunReceipt],
    field_source_url: &str,
) -> Option<String> {
    let target_url = normalize_receipt_url(field_source_url);
    if target_url.is_empty() {
        return None;
    }

    let mut matched_refs: BTreeSet<&str> = BTreeSet::new();
    for receipt in receipts {
        for fetch in &receipt.fetches {
            let requested_norm = normalize_receipt_url(&fetch.requested_url);
            let final_norm = fetch.final_url.as_deref().map(normalize_receipt_url);
            let matches = (!requested_norm.is_empty() && requested_norm == target_url)
                || final_norm.is_some_and(|u| !u.is_empty() && u == target_url);
            if matches {
                let receipt_ref = fetch
                    .final_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| fetch.requested_url.trim());
                if !receipt_ref.is_empty() {
                    matched_refs.insert(receipt_ref);
                }
            }
        }
    }

    if matched_refs.len() == 1 {
        matched_refs.into_iter().next().map(ToString::to_string)
    } else {
        None
    }
}

fn pricing_meta(obs: &PricingDimensionObservation) -> PricingDimensionMeta {
    PricingDimensionMeta {
        meter: serialize_compact(&obs.meter),
        direction: serialize_compact(&obs.direction),
        modality: serialize_compact(&obs.modality),
        denomination: obs.denomination.as_ref().map(serialize_compact),
        scale: obs.scale.as_ref().map(serialize_compact),
        qualifiers: serde_json::to_value(&obs.qualifiers)
            .ok()
            .filter(|v| !is_empty_json(v))
            .map(|v| match v {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            }),
    }
}

fn serialize_compact<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn is_empty_json(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => s.is_empty(),
        serde_json::Value::Array(items) => items.is_empty(),
        serde_json::Value::Object(map) => map.values().all(is_empty_json),
        serde_json::Value::Bool(_) | serde_json::Value::Number(_) => false,
    }
}

fn format_source_tag<T>(field: &ObservedField<T>) -> String {
    format!("{} ({})", field.source_id, field.source_url)
}

fn format_json_compact<T: Serialize>(val: &T) -> String {
    match serde_json::to_value(val) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn non_empty_str(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

fn normalize_non_empty_string(s: String) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn normalize_positive_u64(v: u64) -> Option<u64> {
    (v > 0).then_some(v)
}

fn normalize_lifecycle(status: ObservedLifecycle) -> Option<ObservedLifecycle> {
    match status {
        ObservedLifecycle::Unknown => None,
        other => Some(other),
    }
}

fn parse_catalog_lifecycle(status: &str) -> Option<ObservedLifecycle> {
    match status.trim() {
        "active" => Some(ObservedLifecycle::Active),
        "deprecating" => Some(ObservedLifecycle::Deprecating),
        "deprecated" => Some(ObservedLifecycle::Deprecated),
        "retired" => Some(ObservedLifecycle::Retired),
        _ => None,
    }
}

fn normalize_endpoint_family(s: String) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "unknown" {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn normalize_endpoint_family_list(items: Vec<String>) -> Option<Vec<String>> {
    let normalized: Vec<String> = items
        .into_iter()
        .filter_map(|item| {
            let trimmed = item.trim().to_ascii_lowercase();
            if trimmed.is_empty() || trimmed == "unknown" {
                None
            } else {
                Some(trimmed)
            }
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

fn normalize_decision_api(mut d: ObservedDecisionApi) -> Option<ObservedDecisionApi> {
    d.native_name = non_empty_str(d.native_name.as_deref());
    d.endpoints = d
        .endpoints
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    d.availability = non_empty_str(d.availability.as_deref()).map(|s| s.to_ascii_lowercase());
    d.primitives = d
        .primitives
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    d.supported_input_modalities = d.supported_input_modalities.and_then(|mods| {
        let clean: Vec<String> = mods
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if clean.is_empty() { None } else { Some(clean) }
    });
    d.max_questions_per_request = d.max_questions_per_request.filter(|&v| v >= 1);
    d.context_window = d.context_window.filter(|&v| v >= 1);
    d.confidence_semantics = non_empty_str(d.confidence_semantics.as_deref());
    d.base_model_lineage = non_empty_str(d.base_model_lineage.as_deref());
    d.notes = non_empty_str(d.notes.as_deref());
    Some(d)
}

fn normalize_modalities(mut m: ObservedModalities) -> Option<ObservedModalities> {
    m.input = m
        .input
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    m.output = m
        .output
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if m.input.is_empty() && m.output.is_empty() {
        None
    } else {
        Some(m)
    }
}

fn normalize_modalities_ref(m: &ObservedModalities) -> ObservedModalities {
    normalize_modalities(m.clone()).unwrap_or_default()
}

fn normalize_parameters(mut p: ObservedParameters) -> Option<ObservedParameters> {
    p.supported = p
        .supported
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    p.rejected = p
        .rejected
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    p.deprecated_for_this_model = p
        .deprecated_for_this_model
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Some(p)
}

fn normalize_parameters_ref(p: &ObservedParameters) -> ObservedParameters {
    normalize_parameters(p.clone()).unwrap_or_default()
}

fn combine_offer_confidence(confidences: &[Confidence]) -> OfferConfidence {
    if confidences.is_empty() {
        return OfferConfidence::Unknown;
    }
    let first = confidences[0];
    if confidences.iter().all(|c| *c == first) {
        match first {
            Confidence::Official => OfferConfidence::Official,
            Confidence::Inferred => OfferConfidence::Inferred,
            Confidence::Community => OfferConfidence::Community,
            Confidence::Unknown => OfferConfidence::Unknown,
        }
    } else {
        // Never promote mixed-confidence components to Official.
        OfferConfidence::Unknown
    }
}

fn catalog_offer_confidence(confidence: &str) -> OfferConfidence {
    match confidence.trim() {
        "official" => OfferConfidence::Official,
        "inferred" => OfferConfidence::Inferred,
        "community" => OfferConfidence::Community,
        _ => OfferConfidence::Unknown,
    }
}

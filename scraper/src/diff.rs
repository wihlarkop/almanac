use crate::catalog::{CatalogEntry, PricingState};
use crate::model::ScrapedModel;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug)]
pub enum DiffResult {
    New(ScrapedModel),
    PriceChanged {
        model: ScrapedModel,
        old_input: Option<f64>,
        old_output: Option<f64>,
        kind: PriceChangeKind,
    },
    /// A numeric observation exists, but its price state or dimensions do not
    /// support a safe comparison with the catalog value.
    UnverifiedPrice {
        id: String,
        reason: String,
    },
    /// An active catalog entry for this provider was not found in the current scrape.
    /// This may mean the model was removed from docs (possibly deprecated upstream).
    MissingFromDocs {
        provider: String,
        id: String,
    },
    Conflict {
        id: String,
        reason: String,
    },
}

/// How a scraped price that differs from the catalog should be treated,
/// based on the catalog entry's confidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceChangeKind {
    /// Catalog entry is an `inferred`/stub with no human-verified price —
    /// the scraped value is a safe enrichment.
    Enrich,
    /// Catalog entry is `official` (human-verified) — the scraped value differs,
    /// so flag it for review but do NOT overwrite automatically.
    DriftAlert,
}

pub fn diff(scraped: &[ScrapedModel], catalog: &HashMap<String, CatalogEntry>) -> Vec<DiffResult> {
    let mut results = Vec::new();

    let mut unique = HashMap::<(&str, &str), &ScrapedModel>::new();
    let mut conflicts = BTreeSet::<(&str, &str)>::new();
    for model in scraped {
        let key = (model.provider.as_str(), model.id.as_str());
        if let Some(previous) = unique.get(&key) {
            if previous.input_price != model.input_price
                || previous.output_price != model.output_price
                || previous.price_currency != model.price_currency
                || previous.price_unit != model.price_unit
                || previous.context_window != model.context_window
                || previous.max_output_tokens != model.max_output_tokens
                || previous.display_name != model.display_name
                || {
                    let mut left = previous.input_price_candidates.clone();
                    let mut right = model.input_price_candidates.clone();
                    left.sort_by(f64::total_cmp);
                    right.sort_by(f64::total_cmp);
                    left != right
                }
            {
                conflicts.insert(key);
            }
        } else {
            unique.insert(key, model);
        }
    }
    let mut models: Vec<_> = unique
        .into_iter()
        .filter(|(key, _)| !conflicts.contains(key))
        .map(|(_, model)| model)
        .collect();
    models.sort_by(|a, b| {
        (&a.provider, &a.id, &a.source_url).cmp(&(&b.provider, &b.id, &b.source_url))
    });
    for (_, id) in &conflicts {
        results.push(DiffResult::Conflict {
            id: (*id).into(),
            reason: "conflicting duplicate observations".into(),
        });
    }

    for model in &models {
        match catalog.get(&model.id) {
            None => results.push(DiffResult::New((*model).clone())),
            Some(entry) => {
                if entry.provider != model.provider {
                    results.push(DiffResult::Conflict {
                        id: model.id.clone(),
                        reason: format!(
                            "provider mismatch: observation={}, catalog={}",
                            model.provider, entry.provider
                        ),
                    });
                    continue;
                }
                let has_observed_price = model.input_price.is_some()
                    || model.output_price.is_some()
                    || !model.input_price_candidates.is_empty();
                let comparable = model.price_currency.as_deref() == Some("USD")
                    && model.price_unit.as_deref() == Some("per_million_tokens")
                    && entry.effective_pricing_state() == PricingState::Published
                    && entry.pricing.as_ref().and_then(|p| p.currency.as_deref()) == Some("USD")
                    && entry
                        .pricing
                        .as_ref()
                        .is_some_and(|p| !p.has_non_token_charges());
                if has_observed_price && !comparable {
                    results.push(DiffResult::UnverifiedPrice {
                        id: model.id.clone(),
                        reason: if model.price_currency.as_deref() != Some("USD")
                            || entry.pricing.as_ref().and_then(|p| p.currency.as_deref())
                                != Some("USD")
                        {
                            "price currency is missing or differs; comparison deferred".into()
                        } else if model.price_unit.as_deref() != Some("per_million_tokens")
                            || entry
                                .pricing
                                .as_ref()
                                .is_some_and(|p| p.has_non_token_charges())
                        {
                            "price unit is missing or differs; comparison deferred".into()
                        } else {
                            "catalog pricing state is not published; comparison deferred".into()
                        },
                    });
                    continue;
                }
                let input_changed = comparable && input_drifted(model, entry.input_price());
                let output_changed =
                    comparable && differs_price(model.output_price, entry.output_price());
                if input_changed || output_changed {
                    let kind = if entry.is_official() {
                        PriceChangeKind::DriftAlert
                    } else {
                        PriceChangeKind::Enrich
                    };
                    results.push(DiffResult::PriceChanged {
                        model: (*model).clone(),
                        old_input: entry.input_price(),
                        old_output: entry.output_price(),
                        kind,
                    });
                }
            }
        }
    }

    // Missing-model inference requires an explicit complete-source coverage receipt; this API has none.

    results
}

/// Bridges a BE-19 [`crate::reconcile::ReconciliationResult`] into legacy [`DiffResult`]
/// items for callers not yet consuming [`crate::reconcile::DriftFinding`] directly.
pub fn diff_reconciled(reconciled: &crate::reconcile::ReconciliationResult) -> Vec<DiffResult> {
    use crate::evidence::VerificationStatus;
    use crate::pricing_contract::{BillingMeter, PricingComparisonOutcome};
    use crate::reconcile::DriftKind;

    let mut results = Vec::new();

    for candidate in &reconciled.candidates {
        if !candidate.conflicts.is_empty()
            || candidate.verification_status == VerificationStatus::Conflicting
        {
            let reason = candidate
                .conflicts
                .iter()
                .map(|c| format!("{}: {}", c.field_id, c.detail.reason))
                .collect::<Vec<_>>()
                .join("; ");
            results.push(DiffResult::Conflict {
                id: candidate.model_id.clone(),
                reason: if reason.is_empty() {
                    "conflicting observations".to_string()
                } else {
                    reason
                },
            });
            continue;
        }

        let (obs_input, obs_output, price_currency, price_unit) =
            extract_legacy_token_prices(&candidate.pricing_offers);
        let scraped_model = ScrapedModel {
            id: candidate.model_id.clone(),
            provider: candidate.provider.clone(),
            display_name: candidate.display_name.clone(),
            context_window: candidate.context_window,
            max_output_tokens: candidate.max_output_tokens,
            input_price: obs_input,
            input_price_candidates: Vec::new(),
            output_price: obs_output,
            price_currency,
            price_unit,
            source_url: candidate.source_urls.first().cloned().unwrap_or_default(),
        };

        if !candidate.catalog_exists {
            results.push(DiffResult::New(scraped_model));
            continue;
        }

        let mut old_input: Option<f64> = None;
        let mut old_output: Option<f64> = None;
        let mut has_price_change = false;
        let mut has_unverified_price = false;
        let mut unverified_reason: Option<String> = None;

        for offer_comp in &candidate.pricing_comparisons {
            for comp in &offer_comp.components {
                match &comp.outcome {
                    PricingComparisonOutcome::ComparableChange { old_rate, .. } => {
                        has_price_change = true;
                        let parsed = old_rate.to_canonical_string().parse::<f64>().ok();
                        match comp.meter {
                            BillingMeter::InputTokens => old_input = parsed,
                            BillingMeter::OutputTokens => old_output = parsed,
                            _ => {}
                        }
                    }
                    PricingComparisonOutcome::IncompatibleDimensions { reason }
                    | PricingComparisonOutcome::AmbiguousTier { reason }
                    | PricingComparisonOutcome::UnknownState { reason } => {
                        has_unverified_price = true;
                        if unverified_reason.is_none() {
                            unverified_reason = Some(reason.clone());
                        }
                    }
                    _ => {}
                }
            }
        }

        if has_price_change {
            results.push(DiffResult::PriceChanged {
                model: scraped_model,
                old_input,
                old_output,
                kind: if candidate.catalog_official {
                    PriceChangeKind::DriftAlert
                } else {
                    PriceChangeKind::Enrich
                },
            });
        } else if has_unverified_price {
            results.push(DiffResult::UnverifiedPrice {
                id: candidate.model_id.clone(),
                reason: unverified_reason.unwrap_or_else(|| {
                    "pricing dimensions or state do not support safe comparison".to_string()
                }),
            });
        } else if let Some(finding) = reconciled.findings.iter().find(|f| {
            f.kind == DriftKind::Unverified
                && f.provider == candidate.provider
                && f.model_id.as_deref() == Some(candidate.model_id.as_str())
                && f.field_id.as_deref() == Some("pricing")
        }) {
            results.push(DiffResult::UnverifiedPrice {
                id: candidate.model_id.clone(),
                reason: finding.summary.clone(),
            });
        }
    }

    results
}

fn extract_legacy_token_prices(
    offers: &[crate::pricing_contract::PricingOffer],
) -> (Option<f64>, Option<f64>, Option<String>, Option<String>) {
    use crate::pricing_contract::{BillingMeter, ComponentState, Denomination};

    let Some(offer) = offers.first() else {
        return (None, None, None, None);
    };
    let mut input = None;
    let mut output = None;
    let mut currency = None;

    for comp in &offer.components {
        if comp.state != ComponentState::KnownPrice {
            continue;
        }
        let Some(Denomination::IsoCurrency(curr)) = &comp.denomination else {
            continue;
        };
        let Some(scale) = &comp.scale else {
            continue;
        };
        if scale.denominator != 1_000_000 {
            continue;
        }
        let Some(rate) = comp
            .rate
            .and_then(|r| r.to_canonical_string().parse::<f64>().ok())
        else {
            continue;
        };
        match comp.meter {
            BillingMeter::InputTokens => {
                input = Some(rate);
                currency = Some(curr.clone());
            }
            BillingMeter::OutputTokens => {
                output = Some(rate);
                currency = Some(curr.clone());
            }
            _ => {}
        }
    }

    let unit = currency.as_ref().map(|_| "per_million_tokens".to_string());
    (input, output, currency, unit)
}

fn differs_price(scraped: Option<f64>, catalog: Option<f64>) -> bool {
    match (scraped, catalog) {
        (Some(s), Some(c)) => (s - c).abs() > 0.001,
        (Some(_), None) => true,
        _ => false,
    }
}

/// The scraped input price has drifted from the catalog only if the catalog
/// value matches NONE of the scraped tiers (primary `input_price` plus any
/// `input_price_candidates`). This keeps multi-tier pricing tables from flagging
/// drift just because the catalog tracks a different published tier.
fn input_drifted(model: &ScrapedModel, catalog: Option<f64>) -> bool {
    let scraped: Vec<f64> = model
        .input_price
        .into_iter()
        .chain(model.input_price_candidates.iter().copied())
        .collect();
    match catalog {
        // Catalog has no price yet: drift (enrichment) if the scrape found one.
        None => !scraped.is_empty(),
        Some(c) => !scraped.is_empty() && !scraped.iter().any(|s| (s - c).abs() <= 0.001),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::PricingEntry;

    fn catalog_entry(
        id: &str,
        confidence: &str,
        input: Option<f64>,
        output: Option<f64>,
    ) -> CatalogEntry {
        CatalogEntry {
            id: id.into(),
            provider: "moonshot".into(),
            status: "active".into(),
            context_window: None,
            max_output_tokens: None,
            pricing: Some(PricingEntry {
                currency: Some("USD".into()),
                input,
                output,
                per_minute: None,
                per_million_chars: None,
                ..Default::default()
            }),
            confidence: confidence.into(),
            pricing_state: Some(PricingState::Published),
            ..Default::default()
        }
    }

    fn scraped(id: &str, input: Option<f64>, output: Option<f64>) -> ScrapedModel {
        ScrapedModel {
            id: id.into(),
            provider: "moonshot".into(),
            input_price: input,
            output_price: output,
            source_url: "https://example.com".into(),
            price_currency: Some("USD".into()),
            price_unit: Some("per_million_tokens".into()),
            ..Default::default()
        }
    }

    fn catalog_of(entries: Vec<CatalogEntry>) -> HashMap<String, CatalogEntry> {
        entries.into_iter().map(|e| (e.id.clone(), e)).collect()
    }

    #[test]
    fn conflicting_duplicate_observations_do_not_emit_candidates() {
        let observations = [
            scraped("nova", Some(0.1), None),
            scraped("nova", Some(0.2), None),
        ];
        let results = diff(&observations, &HashMap::new());

        assert!(matches!(results.as_slice(), [DiffResult::Conflict { id, .. }] if id == "nova"));
    }

    #[test]
    fn catalog_matching_any_scraped_tier_is_not_drift() {
        // Provider lists two tiers (0.0048 / 0.0077); catalog tracks the 2nd.
        let catalog = catalog_of(vec![catalog_entry("nova", "official", Some(0.0077), None)]);
        let mut m = scraped("nova", Some(0.0048), None);
        m.input_price_candidates = vec![0.0077];
        let results = diff(&[m], &catalog);
        assert!(
            !results
                .iter()
                .any(|r| matches!(r, DiffResult::PriceChanged { .. })),
            "catalog value matches a published tier — no drift expected"
        );
    }

    #[test]
    fn catalog_matching_no_scraped_tier_is_drift() {
        let catalog = catalog_of(vec![catalog_entry("nova", "official", Some(0.99), None)]);
        let mut m = scraped("nova", Some(0.0048), None);
        m.input_price_candidates = vec![0.0077];
        let results = diff(&[m], &catalog);
        assert!(
            results
                .iter()
                .any(|r| matches!(r, DiffResult::PriceChanged { .. })),
            "catalog value matches no published tier — drift expected"
        );
    }

    #[test]
    fn price_drift_on_official_entry_is_a_drift_alert() {
        let catalog = catalog_of(vec![catalog_entry(
            "kimi",
            "official",
            Some(0.95),
            Some(4.00),
        )]);
        let results = diff(&[scraped("kimi", Some(1.90), Some(8.00))], &catalog);
        match results.as_slice() {
            [
                DiffResult::PriceChanged {
                    kind, old_input, ..
                },
            ] => {
                assert_eq!(*kind, PriceChangeKind::DriftAlert);
                assert_eq!(*old_input, Some(0.95));
            }
            other => panic!("expected one DriftAlert PriceChanged, got {other:?}"),
        }
    }

    #[test]
    fn legacy_zero_price_stub_is_reported_as_unverified() {
        let mut legacy = catalog_entry("kimi", "inferred", Some(0.0), Some(0.0));
        legacy.pricing_state = None;
        let catalog = catalog_of(vec![legacy]);
        let results = diff(&[scraped("kimi", Some(0.95), Some(4.00))], &catalog);
        match results.as_slice() {
            [DiffResult::UnverifiedPrice { id, .. }] => assert_eq!(id, "kimi"),
            other => panic!("expected unverified legacy pricing, got {other:?}"),
        }
    }

    #[test]
    fn non_usd_and_non_token_observations_are_reported_as_unverified() {
        let catalog = catalog_of(vec![catalog_entry("kimi", "official", Some(0.95), None)]);
        let mut observation = scraped("kimi", Some(1.0), None);
        observation.price_currency = Some("EUR".into());
        assert!(matches!(
            diff(&[observation], &catalog).as_slice(),
            [DiffResult::UnverifiedPrice { .. }]
        ));

        let mut observation = scraped("kimi", Some(1.0), None);
        observation.price_unit = Some("per_minute".into());
        assert!(matches!(
            diff(&[observation], &catalog).as_slice(),
            [DiffResult::UnverifiedPrice { .. }]
        ));
    }

    #[test]
    fn matching_price_produces_no_change() {
        let catalog = catalog_of(vec![catalog_entry(
            "kimi",
            "official",
            Some(0.95),
            Some(4.00),
        )]);
        let results = diff(&[scraped("kimi", Some(0.95), Some(4.00))], &catalog);
        assert!(
            !results
                .iter()
                .any(|r| matches!(r, DiffResult::PriceChanged { .. })),
            "no PriceChanged expected when prices match"
        );
    }

    fn five_active_models() -> HashMap<String, CatalogEntry> {
        catalog_of(
            ["m1", "m2", "m3", "m4", "m5"]
                .iter()
                .map(|id| catalog_entry(id, "official", Some(1.0), Some(1.0)))
                .collect(),
        )
    }

    #[test]
    fn missing_from_docs_suppressed_when_coverage_is_low() {
        // Scrape found only 1 of 5 catalog models (20%) — the spider clearly
        // didn't extract everything, so absences are not trustworthy.
        let results = diff(
            &[scraped("m1", Some(1.0), Some(1.0))],
            &five_active_models(),
        );
        assert!(
            !results
                .iter()
                .any(|r| matches!(r, DiffResult::MissingFromDocs { .. })),
            "missing should be suppressed below the coverage threshold"
        );
    }

    #[test]
    fn missing_from_docs_is_never_inferred_without_a_complete_receipt() {
        // Even high model-count coverage is not a provider-run completeness receipt.
        let found: Vec<ScrapedModel> = ["m1", "m2", "m3", "m4"]
            .iter()
            .map(|id| scraped(id, Some(1.0), Some(1.0)))
            .collect();
        let results = diff(&found, &five_active_models());
        let missing: Vec<&str> = results
            .iter()
            .filter_map(|r| match r {
                DiffResult::MissingFromDocs { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        assert!(missing.is_empty());
    }
}

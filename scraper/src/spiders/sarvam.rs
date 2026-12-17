use std::collections::{BTreeMap, HashSet};

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::observation::{
    Confidence, CreatorAttribution, FieldState, ModelObservationBundle, ObservedField,
    PricingDimensionObservation, bound_excerpt,
};
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingQualifiers, BillingScale, BillingUnitKind,
    ComponentState, Denomination, ExactDecimal, PricingModality, SellerRole,
};
use crate::sources::{
    FieldCapability, FollowLinkPolicy, ProviderSourceAdapter, SourceAuthority, SourceCoverageClaim,
    SourceCoverageExpectation, SourceDescriptor, SourceDisposition, SourceExtractionOutput,
    SourceKind, SourceResponse,
};
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

const SARVAM_PROVIDER_ID: &str = "sarvam";
const SARVAM_PARSER_ID: &str = "sarvam_docs";
const SARVAM_PARSER_VERSION: &str = "0.2.0";

const HF_URL: &str =
    "https://huggingface.co/api/models?author=sarvamai&sort=lastModified&direction=-1&limit=100";
const MODELS_URL: &str = "https://docs.sarvam.ai/api/getting-started/models.md";
const DEPRECATED_URL: &str =
    "https://docs.sarvam.ai/api/api-guides-tutorials/models/deprecated-models/llms.txt";
const PRICING_URL: &str = "https://docs.sarvam.ai/api/getting-started/pricing.md";

pub struct SarvamSpider;

impl Spider for SarvamSpider {
    fn name(&self) -> &str {
        SARVAM_PROVIDER_ID
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            HF_URL.into(),
            MODELS_URL.into(),
            DEPRECATED_URL.into(),
            PRICING_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(SpiderOutput::new().items(scrape_sarvam_legacy(res.url, res.body)?))
    }
}

fn scrape_sarvam_legacy(url: &str, body: &str) -> Result<Vec<ScrapedModel>> {
    if url == HF_URL {
        let mut models = crate::spiders::hf::extract_hf_models(
            body,
            SARVAM_PROVIDER_ID,
            &["sarvamai/"],
            &["sarvam-", "prism", "shuka-", "openhathi-"],
        )?;
        for m in &mut models {
            if m.id == "prism" {
                m.id = "sarvam-prism".into();
            }
        }
        return Ok(models);
    }

    if url == MODELS_URL {
        return Ok(extract_sarvam_models_doc(body, url));
    }

    if url == DEPRECATED_URL {
        return Ok(extract_sarvam_deprecated_doc(body, url));
    }

    // Legacy `ScrapedModel` cannot represent introductory vs standard rates or ₹0 input-only billing;
    // discover validated `sarvam-*` model IDs only here and emit typed pricing via `SarvamDocsAdapter`.
    Ok(extract_sarvam_pricing_ids_only(body, url))
}

/// Typed `ProviderSourceAdapter` for Sarvam AI documentation and pricing tables,
/// validating section unit disclosures, column headers, INR currency, direction,
/// billing scale, first-party model identity, and introductory pricing end dates.
pub struct SarvamDocsAdapter;

impl ProviderSourceAdapter for SarvamDocsAdapter {
    fn adapter_id(&self) -> &str {
        "sarvam_docs"
    }

    fn provider_id(&self) -> &str {
        SARVAM_PROVIDER_ID
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        vec![
            SourceDescriptor {
                source_id: "sarvam_hf_api".to_string(),
                provider_id: SARVAM_PROVIDER_ID.to_string(),
                url: HF_URL.to_string(),
                kind: SourceKind::PublicModelListApi,
                declared_capabilities: vec![FieldCapability::ModelId, FieldCapability::DisplayName],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: SARVAM_PARSER_ID.to_string(),
                parser_version: SARVAM_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["huggingface.co".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "sarvam_models_md".to_string(),
                provider_id: SARVAM_PROVIDER_ID.to_string(),
                url: MODELS_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![
                    FieldCapability::ModelId,
                    FieldCapability::ContextWindow,
                ],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: SARVAM_PARSER_ID.to_string(),
                parser_version: SARVAM_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["docs.sarvam.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "sarvam_deprecated_llms".to_string(),
                provider_id: SARVAM_PROVIDER_ID.to_string(),
                url: DEPRECATED_URL.to_string(),
                kind: SourceKind::OfficialChangelog,
                declared_capabilities: vec![FieldCapability::ModelId],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: SARVAM_PARSER_ID.to_string(),
                parser_version: SARVAM_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["docs.sarvam.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::LifecycleChangelog,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "sarvam_pricing_md".to_string(),
                provider_id: SARVAM_PROVIDER_ID.to_string(),
                url: PRICING_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![FieldCapability::ModelId, FieldCapability::Pricing],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: SARVAM_PARSER_ID.to_string(),
                parser_version: SARVAM_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["docs.sarvam.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PricingOnly,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
        ]
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "Sarvam docs returned non-success HTTP status {} for {}",
                    response.status_code, response.final_url
                )),
            );
        }

        if response.final_url == PRICING_URL {
            return Ok(extract_sarvam_pricing_bundles(response));
        }

        let items = scrape_sarvam_legacy(response.final_url, response.body)?;
        let bundles = items
            .iter()
            .map(|item| {
                let mut bundle = ModelObservationBundle::from_legacy_scraped_model(
                    item,
                    &response.source.source_id,
                    response.retrieved_at,
                    &response.source.parser_id,
                    &response.source.parser_version,
                );
                bundle.source_kind = response.source.kind;
                bundle.creator_attribution = Some(sarvam_field(
                    response,
                    FieldState::Known(sarvam_creator_attribution(response.final_url)),
                    Some("Sarvam AI first-party creator source"),
                    Confidence::Official,
                    None,
                ));
                bundle
            })
            .collect();
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations = bundles;
        Ok(output)
    }
}

fn sarvam_creator_attribution(url: &str) -> CreatorAttribution {
    CreatorAttribution {
        claimed_creator: SARVAM_PROVIDER_ID.to_string(),
        authority: SourceAuthority::FirstPartyCreator,
        evidence_url: url.to_string(),
        note: Some("Sarvam AI first-party model documentation / repository.".to_string()),
    }
}

fn sarvam_field<T>(
    response: &SourceResponse<'_>,
    state: FieldState<T>,
    raw_excerpt: Option<&str>,
    confidence: Confidence,
    unsupported_reason: Option<String>,
) -> ObservedField<T> {
    ObservedField {
        state,
        raw_excerpt: raw_excerpt.map(bound_excerpt),
        source_id: response.source.source_id.clone(),
        source_url: response.final_url.to_string(),
        source_kind: response.source.kind,
        retrieved_at: response.retrieved_at.to_string(),
        parser_id: response.source.parser_id.clone(),
        parser_version: response.source.parser_version.clone(),
        confidence,
        unsupported_reason,
    }
}

fn parse_md_cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn is_md_separator_row(cells: &[&str]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            !c.is_empty()
                && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                && c.contains('-')
        })
}

fn extract_sarvam_pricing_ids_only(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut section = "";
    let mut pending_header: Option<Vec<String>> = None;
    let mut model_col: Option<usize> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("### ") {
            section = heading.trim();
            pending_header = None;
            model_col = None;
            continue;
        }
        if section != "Sarvam Models" || !trimmed.starts_with('|') {
            pending_header = None;
            model_col = None;
            continue;
        }
        let cells = parse_md_cells(trimmed);
        if is_md_separator_row(&cells) {
            if let Some(headers) = pending_header.take()
                && headers.len() == cells.len()
            {
                model_col = headers.iter().position(|h| h == "model");
            } else {
                model_col = None;
            }
            continue;
        }
        if let Some(mc) = model_col {
            if let Some(model_cell) = cells.get(mc)
                && let Some(id) = extract_backtick_id(model_cell)
                && id.starts_with("sarvam-")
                && seen.insert(id.clone())
            {
                models.push(ScrapedModel {
                    id,
                    provider: SARVAM_PROVIDER_ID.into(),
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        } else {
            pending_header = Some(cells.into_iter().map(|c| c.to_ascii_lowercase()).collect());
        }
    }

    models
}

fn extract_sarvam_pricing_bundles(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let body = response.body;
    let lower_body = body.to_ascii_lowercase();
    let llm_unit_confirmed = body.contains("All prices are ₹ per 1M tokens");
    let tts_unit_confirmed = lower_body.contains("priced per 1,000 characters");
    let prism_zero_output_confirmed = lower_body.contains("sarvam prism")
        && lower_body.contains("output is ₹0 because it returns probabilities");

    // Extract explicit introductory end date from the note ("through the end of 2026" -> 2026-12-31)
    // only for backticked model IDs explicitly named in that note sentence.
    let mut intro_until_by_model: HashSet<String> = HashSet::new();
    for line in body.lines() {
        let line_lower = line.to_ascii_lowercase();
        if line_lower.contains("introductory pricing")
            && line_lower.contains("through the end of 2026")
        {
            let mut rest = line;
            while let Some(s) = rest.find('`') {
                let after = &rest[s + 1..];
                let Some(e) = after.find('`') else {
                    break;
                };
                intro_until_by_model.insert(after[..e].trim().to_ascii_lowercase());
                rest = &after[e + 1..];
            }
        }
    }

    let mut bundles: BTreeMap<String, Vec<ObservedField<PricingDimensionObservation>>> =
        BTreeMap::new();
    let mut section = "";
    let mut pending_header: Option<Vec<String>> = None;
    let mut active_headers: Option<Vec<String>> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("### ") {
            section = heading.trim();
            pending_header = None;
            active_headers = None;
            continue;
        }
        if !trimmed.starts_with('|') {
            pending_header = None;
            active_headers = None;
            continue;
        }
        let cells = parse_md_cells(trimmed);
        if is_md_separator_row(&cells) {
            if let Some(headers) = pending_header.take()
                && headers.len() == cells.len()
            {
                active_headers = Some(headers);
            } else {
                active_headers = None;
            }
            continue;
        }
        let Some(headers) = active_headers.as_ref() else {
            pending_header = Some(
                cells
                    .into_iter()
                    .map(|c| {
                        c.split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_ascii_lowercase()
                    })
                    .collect(),
            );
            continue;
        };

        if section == "Sarvam Models" && llm_unit_confirmed {
            let Some(model_idx) = headers.iter().position(|h| h == "model") else {
                continue;
            };
            let Some(model_cell) = cells.get(model_idx) else {
                continue;
            };
            let Some(id) = extract_backtick_id(model_cell) else {
                continue;
            };
            if !id.starts_with("sarvam-") {
                continue;
            }

            let status_cell = headers
                .iter()
                .position(|h| h == "status")
                .and_then(|i| cells.get(i))
                .copied()
                .unwrap_or("");
            let is_intro = status_cell
                .to_ascii_lowercase()
                .contains("introductory pricing");
            let effective_until =
                (is_intro && intro_until_by_model.contains(&id)).then(|| "2026-12-31".to_string());
            let plan_eligibility = if status_cell.contains("Serverless") {
                Some("Serverless".to_string())
            } else if status_cell.contains("Provisioned Throughput") {
                Some("Provisioned Throughput".to_string())
            } else {
                None
            };
            let operation = if is_intro { "introductory" } else { "standard" };
            let tier_name = if is_intro { "introductory" } else { "standard" };

            for (idx, header) in headers.iter().enumerate() {
                let Some((meter, direction)) = (match header.as_str() {
                    "input" => Some((BillingMeter::InputTokens, BillingDirection::Input)),
                    "cached input" => Some((
                        BillingMeter::CachedInputTokens,
                        BillingDirection::CachedRead,
                    )),
                    "output" => Some((BillingMeter::OutputTokens, BillingDirection::Output)),
                    _ => None,
                }) else {
                    continue;
                };
                let Some(cell) = cells.get(idx) else {
                    continue;
                };
                match parse_inr_decimal(cell) {
                    InrParse::Amount(dec) if !dec.is_zero() => {
                        bundles.entry(id.clone()).or_default().push(sarvam_field(
                            response,
                            FieldState::Known(PricingDimensionObservation {
                                seller_id: SARVAM_PROVIDER_ID.to_string(),
                                seller_role: Some(SellerRole::Creator),
                                route: None,
                                operation: Some(operation.to_string()),
                                effective_from: None,
                                effective_until: effective_until.clone(),
                                meter,
                                direction,
                                modality: PricingModality::Text,
                                state: ComponentState::KnownPrice,
                                rate: Some(dec),
                                denomination: Denomination::iso_currency("INR").ok(),
                                scale: Some(BillingScale::per_million_tokens()),
                                qualifiers: BillingQualifiers {
                                    tier_name: Some(tier_name.to_string()),
                                    plan_eligibility: plan_eligibility.clone(),
                                    ..Default::default()
                                },
                            }),
                            Some(trimmed),
                            Confidence::Official,
                            None,
                        ));
                    }
                    InrParse::Amount(_)
                        if id == "sarvam-prism"
                            && matches!(direction, BillingDirection::Output)
                            && prism_zero_output_confirmed =>
                    {
                        bundles.entry(id.clone()).or_default().push(sarvam_field(
                            response,
                            FieldState::Known(PricingDimensionObservation {
                                seller_id: SARVAM_PROVIDER_ID.to_string(),
                                seller_role: Some(SellerRole::Creator),
                                route: None,
                                operation: Some(operation.to_string()),
                                effective_from: None,
                                effective_until: effective_until.clone(),
                                meter,
                                direction,
                                modality: PricingModality::Text,
                                state: ComponentState::KnownFree,
                                rate: Some(ExactDecimal::ZERO),
                                denomination: Denomination::iso_currency("INR").ok(),
                                scale: Some(BillingScale::per_million_tokens()),
                                qualifiers: BillingQualifiers {
                                    tier_name: Some(tier_name.to_string()),
                                    plan_eligibility: plan_eligibility.clone(),
                                    notes: Some(
                                        "Billed on input tokens only; output is ₹0 because it returns probabilities, not text."
                                            .to_string(),
                                    ),
                                    ..Default::default()
                                },
                            }),
                            Some(trimmed),
                            Confidence::Official,
                            None,
                        ));
                    }
                    InrParse::Missing => {}
                    InrParse::Amount(_) | InrParse::Ambiguous => {
                        bundles.entry(id.clone()).or_default().push(sarvam_field(
                            response,
                            FieldState::Unknown,
                            Some(cell),
                            Confidence::Unknown,
                            Some(format!(
                                "unverified or zero INR rate '{cell}' for {id}/{header}"
                            )),
                        ));
                    }
                }
            }
        } else if section == "Text to Speech" && tts_unit_confirmed {
            let Some(service_idx) = headers.iter().position(|h| h == "service") else {
                continue;
            };
            let Some(service_cell) = cells.get(service_idx) else {
                continue;
            };
            let id = match service_cell.trim().to_ascii_lowercase().as_str() {
                "bulbul v4 flash" => "bulbul-v4-flash",
                "bulbul v3" => "bulbul-v3",
                _ => continue,
            };
            for (idx, header) in headers.iter().enumerate() {
                let (tier_label, op_slug) = match header.as_str() {
                    "pay as you go" => ("Pay as you go", "pay_as_you_go"),
                    "pro" => ("Pro", "pro"),
                    "growth" => ("Growth", "growth"),
                    "business" => ("Business", "business"),
                    _ => continue,
                };
                let Some(cell) = cells.get(idx) else {
                    continue;
                };
                if let InrParse::Amount(dec) = parse_inr_decimal(cell)
                    && !dec.is_zero()
                    && let Ok(scale) = BillingScale::new(1_000, BillingUnitKind::Characters)
                {
                    bundles
                        .entry(id.to_string())
                        .or_default()
                        .push(sarvam_field(
                            response,
                            FieldState::Known(PricingDimensionObservation {
                                seller_id: SARVAM_PROVIDER_ID.to_string(),
                                seller_role: Some(SellerRole::Creator),
                                route: None,
                                operation: Some(op_slug.to_string()),
                                effective_from: None,
                                effective_until: None,
                                meter: BillingMeter::Characters,
                                direction: BillingDirection::Operation,
                                modality: PricingModality::Audio,
                                state: ComponentState::KnownPrice,
                                rate: Some(dec),
                                denomination: Denomination::iso_currency("INR").ok(),
                                scale: Some(scale),
                                qualifiers: BillingQualifiers {
                                    tier_name: Some(tier_label.to_string()),
                                    notes: Some(
                                        "Priced per 1,000 characters on docs.sarvam.ai".into(),
                                    ),
                                    ..Default::default()
                                },
                            }),
                            Some(trimmed),
                            Confidence::Official,
                            None,
                        ));
                }
            }
        }
    }

    let observations = bundles
        .into_iter()
        .map(|(model_id, pricing_dimensions)| ModelObservationBundle {
            provider: SARVAM_PROVIDER_ID.to_string(),
            model_id,
            source_id: response.source.source_id.clone(),
            source_url: response.final_url.to_string(),
            source_kind: response.source.kind,
            retrieved_at: response.retrieved_at.to_string(),
            parser_id: response.source.parser_id.clone(),
            parser_version: response.source.parser_version.clone(),
            display_name: None,
            model_family: None,
            aliases: Vec::new(),
            replacement: None,
            context_window: None,
            max_output_tokens: None,
            lifecycle_status: None,
            release_date: None,
            deprecation_date: None,
            sunset_date: None,
            modalities: None,
            capabilities: Vec::new(),
            parameters: None,
            endpoint_family: None,
            supported_endpoint_families: None,
            decision_api: None,
            pricing_dimensions,
            creator_attribution: Some(sarvam_field(
                response,
                FieldState::Known(sarvam_creator_attribution(PRICING_URL)),
                Some("Sarvam AI first-party pricing docs"),
                Confidence::Official,
                None,
            )),
            unsupported_fields: Vec::new(),
        })
        .collect();

    let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
    output.observations = observations;
    output
}

enum InrParse {
    Amount(ExactDecimal),
    Missing,
    Ambiguous,
}

fn parse_inr_decimal(cell: &str) -> InrParse {
    let cleaned = cell.replace(',', "").trim().to_string();
    if cleaned.is_empty() || matches!(cleaned.as_str(), "-" | "—" | "N/A" | "n/a") {
        return InrParse::Missing;
    }
    if cleaned.matches('₹').count() != 1 {
        return InrParse::Ambiguous;
    }
    let Some(after) = cleaned.strip_prefix('₹').map(str::trim) else {
        return InrParse::Ambiguous;
    };
    if after.is_empty() || !after.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return InrParse::Ambiguous;
    }
    match ExactDecimal::parse(after) {
        Ok(dec) => InrParse::Amount(dec),
        Err(_) => InrParse::Ambiguous,
    }
}

fn push_unique(
    out: &mut Vec<ScrapedModel>,
    seen: &mut HashSet<String>,
    id: &str,
    context_window: Option<u64>,
    source_url: &str,
) {
    if seen.insert(id.to_string()) {
        out.push(ScrapedModel {
            id: id.to_string(),
            provider: "sarvam".into(),
            context_window,
            source_url: source_url.into(),
            ..Default::default()
        });
    }
}

fn extract_sarvam_models_doc(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    // Only admit first-party Sarvam models; never ingest third-party Token Factory entries.
    if body.contains("/models/saaras") {
        push_unique(&mut models, &mut seen, "saaras-v4", None, source_url);
    }
    if body.contains("/models/bulbul") {
        if body.contains("Bulbul v4 Flash") {
            push_unique(&mut models, &mut seen, "bulbul-v4-flash", None, source_url);
        }
        if body.contains("Bulbul v3") {
            push_unique(&mut models, &mut seen, "bulbul-v3", None, source_url);
        }
    }
    if body.contains("/models/mayura") {
        push_unique(&mut models, &mut seen, "mayura-v1", None, source_url);
    }
    if body.contains("/models/sarvam-translate") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-translate-v1",
            None,
            source_url,
        );
    }
    if body.contains("/models/sarvam-vision") {
        push_unique(&mut models, &mut seen, "sarvam-vision", None, source_url);
    }
    if body.contains("/token-factory/models/sarvam-105b)") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-105b",
            Some(128_000),
            source_url,
        );
    }
    if body.contains("sarvam-105b-conversations") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-105b-conversations",
            Some(32_000),
            source_url,
        );
    }
    if body.contains("/token-factory/models/sarvam-prism") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-prism",
            Some(32_768),
            source_url,
        );
    }

    models
}

fn extract_sarvam_deprecated_doc(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    if body.contains("/models/saarika.md") {
        push_unique(&mut models, &mut seen, "saarika-v2.5", None, source_url);
    }
    if body.contains("/models/sarvam-30b.md") {
        push_unique(&mut models, &mut seen, "sarvam-30b", None, source_url);
    }
    if body.contains("/models/sarvam-m.md") {
        push_unique(&mut models, &mut seen, "sarvam-m", None, source_url);
    }

    models
}

fn extract_backtick_id(line: &str) -> Option<String> {
    let start = line.find('`')?;
    let rest = &line[start + 1..];
    let end = rest.find('`')?;
    let tail = &rest[end + 1..];
    // Reject cells containing multiple distinct backtick identifiers.
    if tail.contains('`') {
        return None;
    }
    Some(rest[..end].trim().to_ascii_lowercase())
}

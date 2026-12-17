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
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};

const RECRAFT_PROVIDER_ID: &str = "recraft";
const RECRAFT_PARSER_ID: &str = "recraft_docs";
const RECRAFT_PARSER_VERSION: &str = "0.2.0";

const AGENTS_MD_URL: &str = "https://www.recraft.ai/docs/api-reference/agents.md";
const MODELS_OVERVIEW_MD_URL: &str = "https://www.recraft.ai/docs/api-reference/models/overview.md";

pub struct RecraftSpider;

/// Typed `ProviderSourceAdapter` for Recraft API docs, preserving resolution (`1K`/`2K`),
/// quality (`raster`/`vector_svg`), and operation distinctions across table rows instead
/// of selecting only the first matching row per model ID.
pub struct RecraftDocsAdapter;

impl ProviderSourceAdapter for RecraftDocsAdapter {
    fn adapter_id(&self) -> &str {
        "recraft_docs"
    }

    fn provider_id(&self) -> &str {
        RECRAFT_PROVIDER_ID
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        vec![
            SourceDescriptor {
                source_id: "recraft_agents_md".to_string(),
                provider_id: RECRAFT_PROVIDER_ID.to_string(),
                url: AGENTS_MD_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![FieldCapability::ModelId, FieldCapability::Pricing],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: RECRAFT_PARSER_ID.to_string(),
                parser_version: RECRAFT_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["www.recraft.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "recraft_models_overview_md".to_string(),
                provider_id: RECRAFT_PROVIDER_ID.to_string(),
                url: MODELS_OVERVIEW_MD_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![FieldCapability::ModelId],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: RECRAFT_PARSER_ID.to_string(),
                parser_version: RECRAFT_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["www.recraft.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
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
                    "Recraft docs returned non-success HTTP status {} for {}",
                    response.status_code, response.final_url
                )),
            );
        }

        Ok(extract_recraft_bundles(response))
    }
}

/// Normalizes a Recraft API model token (e.g. `recraftv4_1_pro` -> `recraft-v4.1-pro`)
/// while preserving minor version dots and skipping `_raster` routing aliases.
fn normalize_recraft_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches('.').to_ascii_lowercase();
    if trimmed.ends_with("_raster") || trimmed.ends_with("-raster") {
        return None;
    }

    let Some(version_rest) = trimmed
        .strip_prefix("recraftv")
        .or_else(|| trimmed.strip_prefix("recraft-v"))
    else {
        return None;
    };

    if !version_rest
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_digit())
    {
        return None;
    }

    // Separate leading major version digits (`4` in `4_1_pro`), then convert a
    // single numeric minor-version segment (`_1` -> `.1`) while turning remaining `_` into `-`.
    let major_end = version_rest
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(version_rest.len());
    let major = &version_rest[..major_end];
    let after_major = &version_rest[major_end..];

    let formatted_rest = if let Some(minor_and_tail) = after_major
        .strip_prefix('_')
        .or_else(|| after_major.strip_prefix('.'))
        && minor_and_tail
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_digit())
    {
        let minor_end = minor_and_tail
            .bytes()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(minor_and_tail.len());
        let minor = &minor_and_tail[..minor_end];
        let tail = minor_and_tail[minor_end..].replace('_', "-");
        format!("{major}.{minor}{tail}")
    } else {
        format!("{major}{}", after_major.replace('_', "-"))
    };

    let normalized = format!("recraft-v{formatted_rest}");
    if normalized.ends_with("-latest")
        || matches!(
            normalized.as_str(),
            "recraft-ai" | "recraft-api" | "recraft-docs" | "recraft-sdk"
        )
    {
        return None;
    }

    if normalized
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
    {
        Some(normalized)
    } else {
        None
    }
}

#[derive(Clone)]
struct ParsedRecraftRow {
    id: String,
    operation: String,
    resolution: Option<String>,
    quality: Option<String>,
    output_label: String,
    price_str: String,
    price_f64: f64,
    raw_line: String,
}

fn slugify_tag(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    out.trim_end_matches('_').to_string()
}

fn parse_recraft_usd_price(cell: &str) -> Option<(String, f64)> {
    let parts: Vec<&str> = cell.split_whitespace().collect();
    if parts.len() != 2 || parts[1] != "USD" {
        return None;
    }
    let price_f64 = parts[0]
        .parse::<f64>()
        .ok()
        .filter(|&p| p.is_finite() && p > 0.0)?;
    if ExactDecimal::parse(parts[0]).is_err() {
        return None;
    }
    Some((parts[0].to_string(), price_f64))
}

fn parse_output_qualifiers(output_cell: Option<&str>) -> (Option<String>, Option<String>, String) {
    let Some(raw) = output_cell.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None, "generate_image".to_string());
    };
    let lower = raw.to_ascii_lowercase();
    let resolution = if lower.contains("2k") {
        Some("2K".to_string())
    } else if lower.contains("1k") {
        Some("1K".to_string())
    } else if lower.contains("4k") {
        Some("4K".to_string())
    } else {
        None
    };
    let quality = if lower.contains("svg") || lower.contains("vector") {
        Some("vector_svg".to_string())
    } else if lower.contains("raster") {
        Some("raster".to_string())
    } else {
        Some(raw.to_string())
    };
    let slug = slugify_tag(raw);
    let op = if slug.is_empty() {
        "generate_image".to_string()
    } else {
        format!("generate_image_{slug}")
    };
    (resolution, quality, op)
}

/// Parses rows of the `agents.md` Markdown models table, preserving resolution/quality/operation
/// distinctions across multiple rows sharing a model ID.
fn parse_agents_table_rows(body: &str) -> Vec<ParsedRecraftRow> {
    let mut rows = Vec::new();
    let mut pending_header: Option<Vec<String>> = None;
    let mut active_cols: Option<(usize, Option<usize>, usize)> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            pending_header = None;
            active_cols = None;
            continue;
        }
        let cols: Vec<&str> = trimmed
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if !cols.is_empty()
            && cols.iter().all(|c| {
                !c.is_empty()
                    && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                    && c.contains('-')
            })
        {
            if let Some(headers) = pending_header.take()
                && headers.len() == cols.len()
            {
                let model_col = headers.iter().position(|h| h == "model" || h == "`model`");
                let output_col = headers.iter().position(|h| h == "output");
                let price_col = headers.iter().position(|h| h == "price");
                active_cols = model_col
                    .zip(price_col)
                    .map(|(mc, pc)| (mc, output_col, pc));
            } else {
                active_cols = None;
            }
            continue;
        }

        if let Some((model_col, output_col, price_col)) = active_cols {
            let Some(first_col) = cols.get(model_col) else {
                continue;
            };
            let Some(start) = first_col.find('`') else {
                continue;
            };
            let rest = &first_col[start + 1..];
            let Some(end) = rest.find('`') else {
                continue;
            };
            let raw_id = &rest[..end];
            let Some(id) = normalize_recraft_id(raw_id) else {
                continue;
            };
            let Some((price_str, price_f64)) = cols
                .get(price_col)
                .and_then(|cell| parse_recraft_usd_price(cell))
            else {
                continue;
            };
            let output_raw = output_col.and_then(|c| cols.get(c)).copied();
            let (resolution, quality, operation) = parse_output_qualifiers(output_raw);
            rows.push(ParsedRecraftRow {
                id,
                operation,
                resolution,
                quality,
                output_label: output_raw.unwrap_or("").to_string(),
                price_str,
                price_f64,
                raw_line: trimmed.to_string(),
            });
        } else {
            pending_header = Some(
                cols.into_iter()
                    .map(|c| c.trim().to_ascii_lowercase())
                    .collect(),
            );
        }
    }
    rows
}

fn extract_agents_table(
    body: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
) -> Vec<ScrapedModel> {
    let mut by_id: BTreeMap<String, Vec<ParsedRecraftRow>> = BTreeMap::new();
    for row in parse_agents_table_rows(body) {
        by_id.entry(row.id.clone()).or_default().push(row);
    }

    let mut models = Vec::new();
    for (id, group) in by_id {
        if !seen.insert(id.clone()) {
            continue;
        }
        // Never pick the first row when multiple pricing rows share a model ID; leave flat
        // legacy pricing unknown when >1 rows apply to the same model ID.
        let flat_price = if group.len() == 1 {
            Some(group[0].price_f64)
        } else {
            None
        };
        models.push(ScrapedModel {
            id,
            provider: RECRAFT_PROVIDER_ID.into(),
            input_price: flat_price,
            price_currency: flat_price.map(|_| "USD".into()),
            price_unit: flat_price.map(|_| "per_image".into()),
            source_url: source_url.into(),
            ..Default::default()
        });
    }
    models
}

fn recraft_field<T>(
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

fn extract_recraft_bundles(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let table_rows = parse_agents_table_rows(response.body);
    let mut per_model_op: BTreeMap<String, BTreeMap<String, Vec<ParsedRecraftRow>>> =
        BTreeMap::new();
    for row in table_rows {
        per_model_op
            .entry(row.id.clone())
            .or_default()
            .entry(row.operation.clone())
            .or_default()
            .push(row);
    }

    let mut seen_ids = HashSet::new();
    let mut bundles = Vec::new();
    let attribution = CreatorAttribution {
        claimed_creator: RECRAFT_PROVIDER_ID.to_string(),
        authority: SourceAuthority::FirstPartyCreator,
        evidence_url: response.final_url.to_string(),
        note: Some("Recraft API documentation enumerates first-party Recraft models.".to_string()),
    };

    for (model_id, ops_map) in per_model_op {
        seen_ids.insert(model_id.clone());
        let mut pricing_dimensions = Vec::new();
        let mut unsupported_fields = Vec::new();

        for (operation, rows) in ops_map {
            let distinct_rates: BTreeMap<&str, &ParsedRecraftRow> =
                rows.iter().map(|r| (r.price_str.as_str(), r)).collect();
            if distinct_rates.len() != 1 {
                let reason = format!(
                    "conflicting Recraft rates for {model_id}/{operation}; refusing to select first row"
                );
                unsupported_fields.push((FieldCapability::Pricing, reason.clone()));
                pricing_dimensions.push(recraft_field(
                    response,
                    FieldState::Unknown,
                    Some(&rows[0].raw_line),
                    Confidence::Unknown,
                    Some(reason),
                ));
                continue;
            }
            let row = &rows[0];
            let Ok(rate) = ExactDecimal::parse(&row.price_str) else {
                continue;
            };
            let notes = (!row.output_label.is_empty())
                .then(|| format!("Output format: {}", row.output_label));
            pricing_dimensions.push(recraft_field(
                response,
                FieldState::Known(PricingDimensionObservation {
                    seller_id: RECRAFT_PROVIDER_ID.to_string(),
                    seller_role: Some(SellerRole::Creator),
                    route: Some("POST /v1/images/generations".to_string()),
                    operation: Some(operation),
                    effective_from: None,
                    effective_until: None,
                    meter: BillingMeter::Images,
                    direction: BillingDirection::Operation,
                    modality: PricingModality::Image,
                    state: ComponentState::KnownPrice,
                    rate: Some(rate),
                    denomination: Denomination::iso_currency("USD").ok(),
                    scale: Some(BillingScale::per_one(BillingUnitKind::Images)),
                    qualifiers: BillingQualifiers {
                        resolution: row.resolution.clone(),
                        quality: row.quality.clone(),
                        notes,
                        ..Default::default()
                    },
                }),
                Some(&row.raw_line),
                Confidence::Official,
                None,
            ));
        }

        bundles.push(ModelObservationBundle {
            provider: RECRAFT_PROVIDER_ID.to_string(),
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
            creator_attribution: Some(recraft_field(
                response,
                FieldState::Known(attribution.clone()),
                Some("Recraft first-party docs"),
                Confidence::Official,
                None,
            )),
            unsupported_fields,
        });
    }

    let extra_legacy =
        extract_recraft_non_table_models(response.body, response.final_url, &mut seen_ids);
    for item in extra_legacy {
        let mut bundle = ModelObservationBundle::from_legacy_scraped_model(
            &item,
            &response.source.source_id,
            response.retrieved_at,
            &response.source.parser_id,
            &response.source.parser_version,
        );
        bundle.source_kind = response.source.kind;
        bundle.creator_attribution = Some(recraft_field(
            response,
            FieldState::Known(attribution.clone()),
            Some("Recraft first-party docs"),
            Confidence::Official,
            None,
        ));
        bundles.push(bundle);
    }

    let claim = if bundles.is_empty() {
        SourceCoverageClaim::PartialOrSubset
    } else {
        SourceCoverageClaim::EnumeratedListedModelsOnly
    };
    let mut output = SourceExtractionOutput::new(claim);
    output.observations = bundles;
    output
}

fn extract_recraft_non_table_models(
    body: &str,
    url: &str,
    seen: &mut HashSet<String>,
) -> Vec<ScrapedModel> {
    let mut models = Vec::new();
    for mut m in extract_model_ids(body, RECRAFT_PROVIDER_ID, url)
        .into_iter()
        .chain(extract_markdown_models(
            body,
            RECRAFT_PROVIDER_ID,
            url,
            &["recraftv", "recraft-v"],
        ))
    {
        if let Some(id) = normalize_recraft_id(&m.id)
            && seen.insert(id.clone())
        {
            m.id = id;
            models.push(m);
        }
    }

    for raw in body.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | '<' | '>'
            )
    }) {
        let candidate = raw
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.');
        if let Some(id) = normalize_recraft_id(candidate)
            && seen.insert(id.clone())
        {
            models.push(ScrapedModel {
                id,
                provider: RECRAFT_PROVIDER_ID.into(),
                source_url: url.into(),
                ..Default::default()
            });
        }
    }

    models
}

impl Spider for RecraftSpider {
    fn name(&self) -> &str {
        "recraft"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![AGENTS_MD_URL.into(), MODELS_OVERVIEW_MD_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = extract_agents_table(res.body, res.url, &mut seen);
        models.extend(extract_recraft_non_table_models(
            res.body, res.url, &mut seen,
        ));

        Ok(SpiderOutput::new().items(models))
    }
}

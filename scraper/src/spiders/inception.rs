use crate::model::ScrapedModel;
use crate::observation::{
    Confidence, CreatorAttribution, FieldState, ModelObservationBundle, ObservedDecisionApi,
    ObservedField, PricingDimensionObservation, bound_excerpt,
};
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingQualifiers, BillingScale, ComponentState, Denomination,
    ExactDecimal, PricingModality, SellerRole,
};
use crate::sources::{
    FieldCapability, FollowLinkPolicy, ProviderSourceAdapter, SourceAuthority, SourceCoverageClaim,
    SourceCoverageExpectation, SourceDescriptor, SourceDisposition, SourceExtractionOutput,
    SourceKind, SourceResponse,
};
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const INCEPTION_PROVIDER_ID: &str = "inception";
const INCEPTION_PARSER_ID: &str = "inception_docs";
const INCEPTION_PARSER_VERSION: &str = "0.2.0";

const MODELS_MD_URL: &str = "https://docs.inceptionlabs.ai/get-started/models.md";
const DECISIONS_MD_URL: &str = "https://docs.inceptionlabs.ai/capabilities/decisions.md";
const LLMS_TXT_URL: &str = "https://docs.inceptionlabs.ai/llms.txt";

pub struct InceptionSpider;

impl Spider for InceptionSpider {
    fn name(&self) -> &str {
        INCEPTION_PROVIDER_ID
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            DECISIONS_MD_URL.into(),
            LLMS_TXT_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(SpiderOutput::new().items(extract_inception_legacy_models(res.url, res.body)))
    }
}

fn extract_inception_legacy_models(url: &str, body: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let is_html = is_html_document(body);

    if !is_html {
        if url.trim_end_matches('/') == MODELS_MD_URL {
            for row in parse_models_table_rows(body) {
                if seen.insert(row.id.clone()) {
                    models.push(ScrapedModel {
                        id: row.id,
                        provider: INCEPTION_PROVIDER_ID.into(),
                        display_name: Some(row.display_name),
                        context_window: row.context_window,
                        max_output_tokens: row.max_output_tokens,
                        input_price: None,
                        input_price_candidates: Vec::new(),
                        output_price: None,
                        price_currency: None,
                        price_unit: None,
                        source_url: url.into(),
                    });
                }
            }
        }
        for m in extract_markdown_models(body, INCEPTION_PROVIDER_ID, url, &["mercury-"]) {
            if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
        if has_bare_mercury_markdown(body) && seen.insert("mercury".to_string()) {
            models.push(bare_mercury(url));
        }
    } else {
        if has_bare_mercury_html(body) && seen.insert("mercury".to_string()) {
            models.push(bare_mercury(url));
        }
        for m in extract_model_ids(body, INCEPTION_PROVIDER_ID, url) {
            if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
    }

    models
}

/// Typed `ProviderSourceAdapter` for Inception Labs documentation, preserving
/// regular vs launch-promotional pricing tiers, `$0` vs billed dimensions,
/// cached-input rates, and Decision API endpoint metadata.
pub struct InceptionDocsAdapter;

impl ProviderSourceAdapter for InceptionDocsAdapter {
    fn adapter_id(&self) -> &str {
        "inception_docs"
    }

    fn provider_id(&self) -> &str {
        INCEPTION_PROVIDER_ID
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        let docs_source =
            |source_id: &str, url: &str, caps: Vec<FieldCapability>, cov| SourceDescriptor {
                source_id: source_id.to_string(),
                provider_id: INCEPTION_PROVIDER_ID.to_string(),
                url: url.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: caps,
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: INCEPTION_PARSER_ID.to_string(),
                parser_version: INCEPTION_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["docs.inceptionlabs.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: cov,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            };

        vec![
            docs_source(
                "inception_models_md",
                MODELS_MD_URL,
                vec![
                    FieldCapability::ModelId,
                    FieldCapability::DisplayName,
                    FieldCapability::ContextWindow,
                    FieldCapability::MaxOutputTokens,
                    FieldCapability::EndpointFamily,
                    FieldCapability::DecisionApi,
                    FieldCapability::Pricing,
                ],
                SourceCoverageExpectation::PartialModelSubset,
            ),
            docs_source(
                "inception_decisions_md",
                DECISIONS_MD_URL,
                vec![
                    FieldCapability::ModelId,
                    FieldCapability::EndpointFamily,
                    FieldCapability::DecisionApi,
                ],
                SourceCoverageExpectation::PartialModelSubset,
            ),
            docs_source(
                "inception_llms_txt",
                LLMS_TXT_URL,
                vec![FieldCapability::ModelId],
                SourceCoverageExpectation::PartialModelSubset,
            ),
        ]
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "Inception docs returned non-success HTTP status {} for {}",
                    response.status_code, response.final_url
                )),
            );
        }

        let effective_url = response.final_url.trim_end_matches('/');
        if !is_html_document(response.body) && effective_url == MODELS_MD_URL {
            return Ok(extract_inception_models_md_bundle(response));
        }

        let legacy_items = extract_inception_legacy_models(response.final_url, response.body);
        let mut bundles = Vec::with_capacity(legacy_items.len());
        for item in &legacy_items {
            let mut bundle = ModelObservationBundle::from_legacy_scraped_model(
                item,
                &response.source.source_id,
                response.retrieved_at,
                &response.source.parser_id,
                &response.source.parser_version,
            );
            bundle.source_kind = response.source.kind;
            bundle.creator_attribution = Some(inception_field(
                response,
                FieldState::Known(inception_creator_attribution()),
                Some("Inception Labs first-party docs"),
                Confidence::Official,
                None,
            ));
            bundles.push(bundle);
        }
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations = bundles;
        Ok(output)
    }
}

fn inception_creator_attribution() -> CreatorAttribution {
    CreatorAttribution {
        claimed_creator: INCEPTION_PROVIDER_ID.to_string(),
        authority: SourceAuthority::FirstPartyCreator,
        evidence_url: MODELS_MD_URL.to_string(),
        note: Some("Inception Labs is the creator of the Mercury model family.".to_string()),
    }
}

fn inception_field<T>(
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

enum InceptionPriceCell {
    Single {
        rate: ExactDecimal,
    },
    PromoPair {
        standard: ExactDecimal,
        promotional: ExactDecimal,
    },
    MissingOrInapplicable,
    Ambiguous(String),
}

struct ParsedInceptionRow {
    id: String,
    display_name: String,
    raw_line: String,
    context_window: Option<u64>,
    max_output_tokens: Option<u64>,
    endpoints: Vec<String>,
    is_decision_api: bool,
    input_price: Option<(String, InceptionPriceCell)>,
    cached_input_price: Option<(String, InceptionPriceCell)>,
    output_price: Option<(String, InceptionPriceCell)>,
    scale_valid: bool,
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

fn parse_single_usd_decimal(raw: &str) -> Option<ExactDecimal> {
    let cleaned = raw
        .replace("\\$", "$")
        .replace(['*', ','], "")
        .trim()
        .to_string();
    if cleaned.is_empty() || matches!(cleaned.as_str(), "-" | "—" | "N/A" | "n/a") {
        return None;
    }
    if cleaned.matches('$').count() != 1 {
        return None;
    }
    let after = cleaned.strip_prefix('$')?.trim();
    if after.is_empty() || !after.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    ExactDecimal::parse(after).ok()
}

fn parse_inception_price_cell(cell: &str) -> InceptionPriceCell {
    let normalized = cell.replace("\\$", "$").trim().to_string();
    if normalized.is_empty() || matches!(normalized.as_str(), "-" | "—" | "N/A" | "n/a") {
        return InceptionPriceCell::MissingOrInapplicable;
    }

    let arrow = if normalized.contains('→') {
        Some("→")
    } else if normalized.contains("->") {
        Some("->")
    } else {
        None
    };

    if let Some(sep) = arrow {
        let parts: Vec<&str> = normalized.split(sep).collect();
        if parts.len() != 2 {
            return InceptionPriceCell::Ambiguous(format!(
                "ambiguous multi-arrow pricing cell '{normalized}'"
            ));
        }
        let left = parts[0].trim();
        let right = parts[1].trim();
        let Some(strike_inner) = left.strip_prefix("~~").and_then(|s| s.strip_suffix("~~")) else {
            return InceptionPriceCell::Ambiguous(format!(
                "arrow pricing cell missing strikethrough regular rate: '{normalized}'"
            ));
        };
        let (Some(standard), Some(promotional)) = (
            parse_single_usd_decimal(strike_inner),
            parse_single_usd_decimal(right),
        ) else {
            return InceptionPriceCell::Ambiguous(format!(
                "failed to parse regular/promotional USD decimals in '{normalized}'"
            ));
        };
        return InceptionPriceCell::PromoPair {
            standard,
            promotional,
        };
    }

    match parse_single_usd_decimal(&normalized) {
        Some(rate) => InceptionPriceCell::Single { rate },
        None => InceptionPriceCell::Ambiguous(format!(
            "unrecognized or multi-value USD pricing cell '{normalized}'"
        )),
    }
}

fn parse_models_table_rows(body: &str) -> Vec<ParsedInceptionRow> {
    let mut rows = Vec::new();
    let mut pending_header: Option<Vec<String>> = None;
    let mut header_map: Option<Vec<String>> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            pending_header = None;
            header_map = None;
            continue;
        }
        let cols = parse_md_cells(trimmed);
        if is_md_separator_row(&cols) {
            if let Some(headers) = pending_header.take()
                && headers.len() == cols.len()
            {
                header_map = Some(headers);
            } else {
                header_map = None;
            }
            continue;
        }

        let Some(headers) = header_map.as_ref() else {
            pending_header = Some(
                cols.into_iter()
                    .map(|c| {
                        c.trim_matches('*')
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_ascii_lowercase()
                    })
                    .collect(),
            );
            continue;
        };

        let col_idx = |pred: fn(&str) -> bool| headers.iter().position(|h| pred(h));
        let Some(model_idx) = col_idx(|h| h == "model") else {
            continue;
        };
        let Some(raw_name_cell) = cols.get(model_idx) else {
            continue;
        };
        let display_name = raw_name_cell.trim_matches('*').trim().to_string();
        let id = display_name.to_ascii_lowercase().replace(' ', "-");
        if !is_inception_model_id(&id) || id == "mercury" {
            continue;
        }

        let input_idx = col_idx(|h| h.starts_with("input price"));
        let cached_idx = col_idx(|h| h.starts_with("cached input price"));
        let output_idx = col_idx(|h| h.starts_with("output price"));
        let endpoints_idx = col_idx(|h| h.contains("endpoint"));
        let context_idx = col_idx(|h| h.contains("context"));
        let max_out_idx = col_idx(|h| h.contains("max output"));

        let header_has_1m_tokens = |idx: Option<usize>| {
            idx.and_then(|i| headers.get(i))
                .is_some_and(|h| h.contains("1m tokens") || h.contains("million tokens"))
        };
        let scale_valid = header_has_1m_tokens(input_idx)
            && cached_idx.is_none_or(|i| {
                headers[i].contains("1m tokens") || headers[i].contains("million tokens")
            })
            && output_idx.is_none_or(|i| {
                headers[i].contains("1m tokens") || headers[i].contains("million tokens")
            });

        let endpoints = endpoints_idx
            .and_then(|i| cols.get(i))
            .map(|cell| {
                let mut eps = Vec::new();
                let mut rest = *cell;
                while let Some(start) = rest.find('`') {
                    let after = &rest[start + 1..];
                    let Some(end) = after.find('`') else {
                        break;
                    };
                    let ep = after[..end].trim().trim_start_matches('/');
                    if !ep.is_empty() {
                        eps.push(format!("POST /{ep}"));
                    }
                    rest = &after[end + 1..];
                }
                eps
            })
            .unwrap_or_default();

        let is_decision_api = endpoints.iter().any(|e| e.contains("v1/decisions"));
        let context_window = context_idx
            .and_then(|i| cols.get(i))
            .and_then(|c| parse_single_context(c));
        let max_output_tokens = max_out_idx
            .and_then(|i| cols.get(i))
            .and_then(|c| parse_plain_token_count(c));

        let read_price = |idx: Option<usize>| {
            idx.and_then(|i| cols.get(i))
                .map(|raw| ((*raw).to_string(), parse_inception_price_cell(raw)))
        };

        rows.push(ParsedInceptionRow {
            id,
            display_name,
            raw_line: trimmed.to_string(),
            context_window,
            max_output_tokens,
            endpoints,
            is_decision_api,
            input_price: read_price(input_idx),
            cached_input_price: read_price(cached_idx),
            output_price: read_price(output_idx),
            scale_valid,
        });
    }

    rows
}

#[allow(clippy::too_many_arguments)]
fn build_inception_pricing_dim(
    response: &SourceResponse<'_>,
    meter: BillingMeter,
    direction: BillingDirection,
    modality: PricingModality,
    route: Option<&str>,
    operation: &str,
    tier_name: &str,
    rate: ExactDecimal,
    notes: Option<String>,
    raw_excerpt: &str,
) -> ObservedField<PricingDimensionObservation> {
    let state = if rate.is_zero() {
        ComponentState::KnownFree
    } else {
        ComponentState::KnownPrice
    };
    inception_field(
        response,
        FieldState::Known(PricingDimensionObservation {
            seller_id: INCEPTION_PROVIDER_ID.to_string(),
            seller_role: Some(SellerRole::Creator),
            route: route.map(ToString::to_string),
            operation: Some(operation.to_string()),
            effective_from: None,
            effective_until: None,
            meter,
            direction,
            modality,
            state,
            rate: Some(rate),
            denomination: Denomination::iso_currency("USD").ok(),
            scale: Some(BillingScale::per_million_tokens()),
            qualifiers: BillingQualifiers {
                tier_name: Some(tier_name.to_string()),
                notes,
                ..Default::default()
            },
        }),
        Some(raw_excerpt),
        Confidence::Official,
        None,
    )
}

fn push_inception_cell_dims(
    response: &SourceResponse<'_>,
    out: &mut Vec<ObservedField<PricingDimensionObservation>>,
    meter: BillingMeter,
    direction: BillingDirection,
    modality: PricingModality,
    route: Option<&str>,
    raw_cell: &str,
    parsed: InceptionPriceCell,
) {
    match parsed {
        InceptionPriceCell::Single { rate } => {
            let notes = if rate.is_zero() {
                Some("Explicitly listed as $0 on docs.inceptionlabs.ai".to_string())
            } else {
                None
            };
            out.push(build_inception_pricing_dim(
                response, meter, direction, modality, route, "standard", "standard", rate, notes,
                raw_cell,
            ));
        }
        InceptionPriceCell::PromoPair {
            standard,
            promotional,
        } => {
            out.push(build_inception_pricing_dim(
                response,
                meter.clone(),
                direction,
                modality,
                route,
                "standard",
                "standard",
                standard,
                Some(
                    "Regular price shown struck through alongside active launch promotional offer"
                        .to_string(),
                ),
                raw_cell,
            ));
            out.push(build_inception_pricing_dim(
                response,
                meter,
                direction,
                modality,
                route,
                "promotional",
                "promotional",
                promotional,
                Some(
                    "Undated launch promotional offer rate (no end date specified in models table)"
                        .to_string(),
                ),
                raw_cell,
            ));
        }
        InceptionPriceCell::MissingOrInapplicable => {}
        InceptionPriceCell::Ambiguous(reason) => {
            out.push(inception_field(
                response,
                FieldState::Unknown,
                Some(raw_cell),
                Confidence::Unknown,
                Some(reason),
            ));
        }
    }
}

fn extract_inception_models_md_bundle(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let rows = parse_models_table_rows(response.body);
    let mut seen = HashSet::new();
    let mut bundles = Vec::new();

    for row in rows {
        seen.insert(row.id.clone());
        let route_str = match row.endpoints.as_slice() {
            [] => None,
            [single] => Some(single.clone()),
            many => Some(many.join(", ")),
        };
        let modality = if row.is_decision_api {
            PricingModality::Decision
        } else {
            PricingModality::Text
        };

        let mut pricing_dimensions = Vec::new();
        let mut unsupported_fields = Vec::new();
        if !row.scale_valid {
            let reason = "Inception models table header did not confirm USD per-1M-token pricing"
                .to_string();
            unsupported_fields.push((FieldCapability::Pricing, reason.clone()));
            pricing_dimensions.push(inception_field(
                response,
                FieldState::Unknown,
                Some(&row.raw_line),
                Confidence::Unknown,
                Some(reason),
            ));
        } else {
            if let Some((raw, parsed)) = row.input_price {
                push_inception_cell_dims(
                    response,
                    &mut pricing_dimensions,
                    BillingMeter::InputTokens,
                    BillingDirection::Input,
                    modality,
                    route_str.as_deref(),
                    &raw,
                    parsed,
                );
            }
            if let Some((raw, parsed)) = row.cached_input_price {
                push_inception_cell_dims(
                    response,
                    &mut pricing_dimensions,
                    BillingMeter::CachedInputTokens,
                    BillingDirection::CachedRead,
                    modality,
                    route_str.as_deref(),
                    &raw,
                    parsed,
                );
            }
            if let Some((raw, parsed)) = row.output_price {
                push_inception_cell_dims(
                    response,
                    &mut pricing_dimensions,
                    BillingMeter::OutputTokens,
                    BillingDirection::Output,
                    modality,
                    route_str.as_deref(),
                    &raw,
                    parsed,
                );
            }
        }

        let decision_api = if row.is_decision_api {
            Some(inception_field(
                response,
                FieldState::Known(ObservedDecisionApi {
                    native: true,
                    native_name: None,
                    endpoints: row.endpoints.clone(),
                    availability: Some("hosted_api".to_string()),
                    primitives: Vec::new(),
                    supported_input_modalities: None,
                    max_questions_per_request: None,
                    context_window: None,
                    probabilities_supported: None,
                    confidence_semantics: None,
                    base_model_lineage: None,
                    notes: None,
                }),
                Some(&row.raw_line),
                Confidence::Official,
                None,
            ))
        } else {
            None
        };

        bundles.push(ModelObservationBundle {
            provider: INCEPTION_PROVIDER_ID.to_string(),
            model_id: row.id,
            source_id: response.source.source_id.clone(),
            source_url: response.final_url.to_string(),
            source_kind: response.source.kind,
            retrieved_at: response.retrieved_at.to_string(),
            parser_id: response.source.parser_id.clone(),
            parser_version: response.source.parser_version.clone(),
            display_name: Some(inception_field(
                response,
                FieldState::Known(row.display_name),
                Some(&row.raw_line),
                Confidence::Official,
                None,
            )),
            model_family: None,
            aliases: Vec::new(),
            replacement: None,
            context_window: row.context_window.map(|limit| {
                let raw = limit.to_string();
                inception_field(
                    response,
                    FieldState::Known(limit),
                    Some(&raw),
                    Confidence::Official,
                    None,
                )
            }),
            max_output_tokens: row.max_output_tokens.map(|limit| {
                let raw = limit.to_string();
                inception_field(
                    response,
                    FieldState::Known(limit),
                    Some(&raw),
                    Confidence::Official,
                    None,
                )
            }),
            lifecycle_status: None,
            release_date: None,
            deprecation_date: None,
            sunset_date: None,
            modalities: None,
            capabilities: Vec::new(),
            parameters: None,
            endpoint_family: row.is_decision_api.then(|| {
                inception_field(
                    response,
                    FieldState::Known("decisions".to_string()),
                    Some(&row.raw_line),
                    Confidence::Official,
                    None,
                )
            }),
            supported_endpoint_families: None,
            decision_api,
            pricing_dimensions,
            creator_attribution: Some(inception_field(
                response,
                FieldState::Known(inception_creator_attribution()),
                Some("Inception Labs first-party models docs"),
                Confidence::Official,
                None,
            )),
            unsupported_fields,
        });
    }

    for extra in extract_inception_legacy_models(response.final_url, response.body) {
        if seen.insert(extra.id.clone()) {
            let mut bundle = ModelObservationBundle::from_legacy_scraped_model(
                &extra,
                &response.source.source_id,
                response.retrieved_at,
                &response.source.parser_id,
                &response.source.parser_version,
            );
            bundle.source_kind = response.source.kind;
            bundle.creator_attribution = Some(inception_field(
                response,
                FieldState::Known(inception_creator_attribution()),
                Some("Inception Labs first-party models docs"),
                Confidence::Official,
                None,
            ));
            bundles.push(bundle);
        }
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

fn parse_single_context(cell: &str) -> Option<u64> {
    let cleaned = cell.trim();
    if let Some(after) = cleaned.strip_prefix("Chat:") {
        return parse_plain_token_count(after.trim());
    }
    None
}

fn parse_plain_token_count(text: &str) -> Option<u64> {
    let cleaned = text.trim().replace(',', "").to_ascii_lowercase();
    if cleaned.is_empty() || cleaned == "—" || cleaned == "-" {
        return None;
    }
    if let Some(num) = cleaned.strip_suffix('m') {
        return num.parse::<f64>().ok().map(|v| (v * 1_000_000.0) as u64);
    }
    if let Some(num) = cleaned.strip_suffix('k') {
        return num.parse::<f64>().ok().map(|v| (v * 1_000.0) as u64);
    }
    cleaned.parse::<u64>().ok()
}

fn bare_mercury(source_url: &str) -> ScrapedModel {
    ScrapedModel {
        id: "mercury".into(),
        provider: "inception".into(),
        source_url: source_url.into(),
        ..Default::default()
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_inception_model_id(id: &str) -> bool {
    (id == "mercury" || id.starts_with("mercury-"))
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

fn has_bare_mercury_markdown(body: &str) -> bool {
    body.contains("`mercury`")
}

fn has_bare_mercury_html(html: &str) -> bool {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("code, pre").unwrap();
    doc.select(&sel).any(|el| {
        el.text()
            .collect::<String>()
            .split_whitespace()
            .any(|tok| tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == "mercury")
    })
}

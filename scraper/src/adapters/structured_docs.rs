//! Reusable structured documentation, HTML table, Next.js `__NEXT_DATA__`,
//! JSON-LD, and bounded follow-link extraction adapters (BE-18 / issue #73).
//!
//! All extractors fail closed: missing facts remain `None`/`Unknown`, raw
//! excerpts are whitespace-normalized and bounded to `MAX_RAW_EXCERPT_BYTES`,
//! pricing is never synthesized without explicit currency + unit + rate, and
//! unsupported capabilities are recorded explicitly.

use crate::observation::{
    Confidence, CreatorAttribution, FieldState, ModelObservationBundle, ObservedField,
    ObservedLifecycle, ObservedModalities, PricingDimensionObservation, bound_excerpt,
};
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingMode, BillingQualifiers, BillingScale, ComponentState,
    Denomination, ExactDecimal, PricingModality,
};
use crate::sources::{
    FieldCapability, FollowLinkPolicy, ProviderSourceAdapter, SourceAuthority, SourceCoverageClaim,
    SourceCoverageExpectation, SourceDescriptor, SourceDisposition, SourceExtractionOutput,
    SourceKind, SourceResponse,
};
use crate::spiders::doc_page::looks_like_model_id;
use reqwest::Url;
use scraper::{ElementRef, Html, Selector};
use std::collections::{HashMap, HashSet};

/// Default upper bound on `<script type="application/ld+json">` blocks parsed per page.
pub const DEFAULT_MAX_JSON_LD_BLOCKS: usize = 16;

/// Maximum UTF-8 byte length accepted for a single inline JSON-LD or `__NEXT_DATA__` script block.
pub const MAX_STRUCTURED_SCRIPT_BYTES: usize = 512 * 1024;

const MAX_JSON_WALK_DEPTH: usize = 16;
const MAX_JSON_WALK_ITEMS: usize = 500;
const MAX_TABLE_ROWS: usize = 256;
const MAX_TABLE_COLS: usize = 64;
const MAX_FOLLOW_LINKS_HARD_CAP: usize = 200;

const PARSER_VERSION: &str = "1.0.0";

/// Options controlling reusable HTML feature-matrix table extraction.
#[derive(Debug, Clone)]
pub struct FeatureMatrixOptions {
    /// Accepted header names (case-insensitive) for column 0 in a `Feature | Model A | Model B` matrix.
    pub feature_header_hints: Vec<String>,
    /// Optional ISO-4217 currency code applied only when `$` appears without an explicit ISO code.
    /// Defaults to `None` (fail-closed: ambiguous `$` alone never produces `KnownPrice`).
    pub default_dollar_currency: Option<String>,
}

impl Default for FeatureMatrixOptions {
    fn default() -> Self {
        Self {
            feature_header_hints: vec![
                "feature".to_string(),
                "specification".to_string(),
                "attribute".to_string(),
                "property".to_string(),
            ],
            default_dollar_currency: None,
        }
    }
}

/// Maps source authorship authority to the baseline observation confidence level.
pub fn confidence_for_authority(authority: SourceAuthority) -> Confidence {
    match authority {
        SourceAuthority::FirstPartyCreator => Confidence::Official,
        SourceAuthority::MixedCreatorHostPlatform => Confidence::Inferred,
        SourceAuthority::ThirdPartyHostExcluded | SourceAuthority::Unverified => {
            Confidence::Unknown
        }
    }
}

fn inferred_confidence_for_authority(authority: SourceAuthority) -> Confidence {
    match authority {
        SourceAuthority::FirstPartyCreator | SourceAuthority::MixedCreatorHostPlatform => {
            Confidence::Inferred
        }
        SourceAuthority::ThirdPartyHostExcluded | SourceAuthority::Unverified => {
            Confidence::Unknown
        }
    }
}

fn effective_source_url<'a>(response: &'a SourceResponse<'_>) -> &'a str {
    if response.final_url.is_empty() {
        response.requested_url
    } else {
        response.final_url
    }
}

fn make_observed_field<T>(
    response: &SourceResponse<'_>,
    state: FieldState<T>,
    raw_excerpt: Option<&str>,
    confidence: Confidence,
    unsupported_reason: Option<String>,
) -> ObservedField<T> {
    ObservedField {
        state,
        raw_excerpt: raw_excerpt.map(bound_excerpt).filter(|s| !s.is_empty()),
        source_id: response.source.source_id.clone(),
        source_url: effective_source_url(response).to_string(),
        source_kind: response.source.kind,
        retrieved_at: response.retrieved_at.to_string(),
        parser_id: response.source.parser_id.clone(),
        parser_version: response.source.parser_version.clone(),
        confidence,
        unsupported_reason,
    }
}

fn new_bundle(response: &SourceResponse<'_>, model_id: String) -> ModelObservationBundle {
    ModelObservationBundle {
        provider: response.source.provider_id.clone(),
        model_id,
        source_id: response.source.source_id.clone(),
        source_url: effective_source_url(response).to_string(),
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
        pricing_dimensions: Vec::new(),
        creator_attribution: None,
        unsupported_fields: Vec::new(),
    }
}

fn push_unsupported_if_absent(
    unsupported: &mut Vec<(FieldCapability, String)>,
    capability: FieldCapability,
    reason: String,
) {
    if !unsupported.iter().any(|(cap, _)| *cap == capability) {
        unsupported.push((capability, reason));
    }
}

fn finalize_bundle_unsupported(bundle: &mut ModelObservationBundle, context_label: &str) {
    let missing =
        |cap: FieldCapability| format!("{context_label} did not observe {}", cap.as_str());

    if bundle.display_name.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::DisplayName,
            missing(FieldCapability::DisplayName),
        );
    }
    if bundle.model_family.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::ModelFamily,
            missing(FieldCapability::ModelFamily),
        );
    }
    if bundle.aliases.is_empty() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Alias,
            missing(FieldCapability::Alias),
        );
    }
    if bundle.replacement.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Replacement,
            missing(FieldCapability::Replacement),
        );
    }
    if bundle.context_window.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::ContextWindow,
            missing(FieldCapability::ContextWindow),
        );
    }
    if bundle.max_output_tokens.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::MaxOutputTokens,
            missing(FieldCapability::MaxOutputTokens),
        );
    }
    if bundle.lifecycle_status.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::LifecycleStatus,
            missing(FieldCapability::LifecycleStatus),
        );
    }
    if bundle.release_date.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::ReleaseDate,
            missing(FieldCapability::ReleaseDate),
        );
    }
    if bundle.deprecation_date.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::DeprecationDate,
            missing(FieldCapability::DeprecationDate),
        );
    }
    if bundle.sunset_date.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::SunsetDate,
            missing(FieldCapability::SunsetDate),
        );
    }
    if bundle.modalities.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Modalities,
            missing(FieldCapability::Modalities),
        );
    }
    if bundle.capabilities.is_empty() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Capabilities,
            missing(FieldCapability::Capabilities),
        );
    }
    if bundle.parameters.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Parameters,
            missing(FieldCapability::Parameters),
        );
    }
    if bundle.endpoint_family.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::EndpointFamily,
            missing(FieldCapability::EndpointFamily),
        );
    }
    if bundle.supported_endpoint_families.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::SupportedEndpointFamilies,
            missing(FieldCapability::SupportedEndpointFamilies),
        );
    }
    if bundle.decision_api.is_none() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::DecisionApi,
            missing(FieldCapability::DecisionApi),
        );
    }
    if bundle.pricing_dimensions.is_empty() {
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Pricing,
            missing(FieldCapability::Pricing),
        );
    }
}

fn bundle_supports_capability(bundle: &ModelObservationBundle, cap: FieldCapability) -> bool {
    match cap {
        FieldCapability::ModelId => !bundle.model_id.is_empty(),
        FieldCapability::DisplayName => bundle
            .display_name
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::ModelFamily => bundle
            .model_family
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::Alias => bundle.aliases.iter().any(|f| f.state.is_known()),
        FieldCapability::Replacement => bundle
            .replacement
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::ContextWindow => bundle
            .context_window
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::MaxOutputTokens => bundle
            .max_output_tokens
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::LifecycleStatus => bundle
            .lifecycle_status
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::ReleaseDate => bundle
            .release_date
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::DeprecationDate => bundle
            .deprecation_date
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::SunsetDate => bundle
            .sunset_date
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::Modalities => bundle
            .modalities
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::Capabilities => bundle.capabilities.iter().any(|f| f.state.is_known()),
        FieldCapability::Parameters => bundle
            .parameters
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::EndpointFamily => bundle
            .endpoint_family
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::SupportedEndpointFamilies => bundle
            .supported_endpoint_families
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::DecisionApi => bundle
            .decision_api
            .as_ref()
            .is_some_and(|f| f.state.is_known()),
        FieldCapability::Pricing => bundle.pricing_dimensions.iter().any(|f| f.state.is_known()),
    }
}

fn compute_output_unsupported_fields(
    source: &SourceDescriptor,
    observations: &[ModelObservationBundle],
) -> Vec<(FieldCapability, String)> {
    const ALL_CAPABILITIES: &[FieldCapability] = &[
        FieldCapability::ModelId,
        FieldCapability::DisplayName,
        FieldCapability::ModelFamily,
        FieldCapability::Alias,
        FieldCapability::Replacement,
        FieldCapability::ContextWindow,
        FieldCapability::MaxOutputTokens,
        FieldCapability::LifecycleStatus,
        FieldCapability::ReleaseDate,
        FieldCapability::DeprecationDate,
        FieldCapability::SunsetDate,
        FieldCapability::Modalities,
        FieldCapability::Capabilities,
        FieldCapability::Parameters,
        FieldCapability::EndpointFamily,
        FieldCapability::SupportedEndpointFamilies,
        FieldCapability::DecisionApi,
        FieldCapability::Pricing,
    ];

    let mut out = Vec::new();
    for &cap in ALL_CAPABILITIES {
        if observations
            .iter()
            .any(|bundle| bundle_supports_capability(bundle, cap))
        {
            continue;
        }
        let specific_reason = observations.iter().find_map(|bundle| {
            bundle
                .unsupported_fields
                .iter()
                .find(|(c, _)| *c == cap)
                .map(|(_, reason)| reason.clone())
        });
        let reason = specific_reason.unwrap_or_else(|| {
            format!(
                "source '{}' did not yield observed {}",
                source.source_id,
                cap.as_str()
            )
        });
        out.push((cap, reason));
    }
    out
}

fn merge_bundles(
    primary: &mut Vec<ModelObservationBundle>,
    extras: Vec<ModelObservationBundle>,
    context_label: &str,
) {
    let mut index_by_id: HashMap<String, usize> = primary
        .iter()
        .enumerate()
        .map(|(idx, b)| (b.model_id.clone(), idx))
        .collect();

    for extra in extras {
        if let Some(&idx) = index_by_id.get(&extra.model_id) {
            let target = &mut primary[idx];
            if target.display_name.is_none() {
                target.display_name = extra.display_name;
            }
            if target.model_family.is_none() {
                target.model_family = extra.model_family;
            }
            if target.replacement.is_none() {
                target.replacement = extra.replacement;
            }
            if target.context_window.is_none() {
                target.context_window = extra.context_window;
            }
            if target.max_output_tokens.is_none() {
                target.max_output_tokens = extra.max_output_tokens;
            }
            if target.lifecycle_status.is_none() {
                target.lifecycle_status = extra.lifecycle_status;
            }
            if target.release_date.is_none() {
                target.release_date = extra.release_date;
            }
            if target.deprecation_date.is_none() {
                target.deprecation_date = extra.deprecation_date;
            }
            if target.sunset_date.is_none() {
                target.sunset_date = extra.sunset_date;
            }
            if target.modalities.is_none() {
                target.modalities = extra.modalities;
            }
            if target.parameters.is_none() {
                target.parameters = extra.parameters;
            }
            if target.endpoint_family.is_none() {
                target.endpoint_family = extra.endpoint_family;
            }
            if target.supported_endpoint_families.is_none() {
                target.supported_endpoint_families = extra.supported_endpoint_families;
            }
            if target.decision_api.is_none() {
                target.decision_api = extra.decision_api;
            }
            if target.creator_attribution.is_none() {
                target.creator_attribution = extra.creator_attribution;
            }
            for alias in extra.aliases {
                if let Some(a) = alias.state.as_known() {
                    let already = target
                        .aliases
                        .iter()
                        .any(|existing| existing.state.as_known() == Some(a));
                    if !already {
                        target.aliases.push(alias);
                    }
                }
            }
            for cap in extra.capabilities {
                if let Some((name, _)) = cap.state.as_known() {
                    let already = target.capabilities.iter().any(|existing| {
                        existing
                            .state
                            .as_known()
                            .is_some_and(|(existing_name, _)| existing_name == name)
                    });
                    if !already {
                        target.capabilities.push(cap);
                    }
                }
            }
            if target.pricing_dimensions.is_empty() {
                target.pricing_dimensions = extra.pricing_dimensions;
            }
            target.unsupported_fields.clear();
            finalize_bundle_unsupported(target, context_label);
        } else {
            index_by_id.insert(extra.model_id.clone(), primary.len());
            primary.push(extra);
        }
    }
}

fn normalize_whitespace(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_first_h1(doc: &Html) -> Option<String> {
    let h1_sel = Selector::parse("h1").expect("valid static h1 selector");
    doc.select(&h1_sel)
        .map(|el| normalize_whitespace(&el.text().collect::<String>()))
        .find(|s| !s.is_empty())
}

/// Parses token counts such as `"1,048,576"`, `"200K tokens"`, `"1.5M"`, or `"200 thousand"`.
/// Rejects zero and guards against non-multiplier words containing `'k'` or `'m'`.
pub fn parse_token_count(text: &str) -> Option<u64> {
    let tokens: Vec<String> = text
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '.'))
                .to_string()
        })
        .filter(|t| !t.is_empty())
        .collect();

    for (idx, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        let next_lower = tokens
            .get(idx + 1)
            .map(|t| t.to_ascii_lowercase())
            .unwrap_or_default();

        if let Some(num_part) = lower.strip_suffix('m')
            && !num_part.is_empty()
            && num_part
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'.' || b == b',')
            && let Ok(val) = num_part.replace(',', "").parse::<f64>()
            && val.is_finite()
            && val > 0.0
        {
            let scaled = (val * 1_000_000.0).round();
            if scaled.is_finite() && scaled >= 1.0 && scaled <= u64::MAX as f64 {
                return Some(scaled as u64);
            }
        }

        if let Some(num_part) = lower.strip_suffix('k')
            && !num_part.is_empty()
            && num_part
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'.' || b == b',')
            && let Ok(val) = num_part.replace(',', "").parse::<f64>()
            && val.is_finite()
            && val > 0.0
        {
            let scaled = (val * 1_000.0).round();
            if scaled.is_finite() && scaled >= 1.0 && scaled <= u64::MAX as f64 {
                return Some(scaled as u64);
            }
        }

        let cleaned_digits = lower.replace(',', "");
        if !cleaned_digits.is_empty() && cleaned_digits.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(base) = cleaned_digits.parse::<u64>()
                && base > 0
            {
                if matches!(next_lower.as_str(), "million" | "m" | "mtok") {
                    return base.checked_mul(1_000_000);
                }
                if matches!(next_lower.as_str(), "thousand" | "k") {
                    return base.checked_mul(1_000);
                }
                return Some(base);
            }
        } else if !cleaned_digits.is_empty()
            && cleaned_digits
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'.')
            && let Ok(val) = cleaned_digits.parse::<f64>()
            && val.is_finite()
            && val > 0.0
        {
            if matches!(next_lower.as_str(), "million" | "m" | "mtok") {
                let scaled = (val * 1_000_000.0).round();
                if scaled.is_finite() && scaled <= u64::MAX as f64 {
                    return Some(scaled as u64);
                }
            }
            if matches!(next_lower.as_str(), "thousand" | "k") {
                let scaled = (val * 1_000.0).round();
                if scaled.is_finite() && scaled <= u64::MAX as f64 {
                    return Some(scaled as u64);
                }
            }
        }
    }

    None
}

// ── 1. JSON-LD & __NEXT_DATA__ Extraction ─────────────────────────────────────

/// Parses up to `max_blocks` `<script type="application/ld+json">` elements from `html`.
///
/// Oversized script payloads (`> MAX_STRUCTURED_SCRIPT_BYTES`) and malformed JSON blocks
/// are skipped safely without failing the page extraction.
pub fn extract_json_ld_blocks(html: &str, max_blocks: usize) -> Vec<serde_json::Value> {
    if max_blocks == 0 {
        return Vec::new();
    }

    let doc = Html::parse_document(html);
    let script_sel = Selector::parse("script[type]").expect("valid static script[type] selector");
    let mut blocks = Vec::new();

    for el in doc.select(&script_sel) {
        if blocks.len() >= max_blocks {
            break;
        }
        let Some(type_attr) = el.value().attr("type") else {
            continue;
        };
        let media_type = type_attr.split(';').next().unwrap_or("").trim();
        if !media_type.eq_ignore_ascii_case("application/ld+json") {
            continue;
        }

        let raw = el.text().collect::<String>();
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_STRUCTURED_SCRIPT_BYTES {
            continue;
        }

        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
            blocks.push(value);
        }
    }

    blocks
}

/// Extracts bounded `__NEXT_DATA__` JSON payload from `<script id="__NEXT_DATA__">`.
pub fn extract_next_data_block(html: &str, max_bytes: usize) -> Option<serde_json::Value> {
    if max_bytes == 0 {
        return None;
    }

    let doc = Html::parse_document(html);
    let script_sel =
        Selector::parse("script#__NEXT_DATA__").expect("valid static __NEXT_DATA__ selector");
    let el = doc.select(&script_sel).next()?;
    let raw = el.text().collect::<String>();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > max_bytes.min(MAX_STRUCTURED_SCRIPT_BYTES) {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(trimmed).ok()
}

/// Extracts `ModelObservationBundle`s from `<script type="application/ld+json">` blocks
/// describing documented software or AI model schema objects.
pub fn extract_json_ld_models(
    response: &SourceResponse<'_>,
    max_blocks: usize,
) -> Vec<ModelObservationBundle> {
    let blocks = extract_json_ld_blocks(response.body, max_blocks);
    let mut bundles = Vec::new();
    for block in &blocks {
        collect_json_ld_models(response, block, 0, &mut bundles);
    }
    bundles
}

/// Extracts `ModelObservationBundle`s from a bounded Next.js `__NEXT_DATA__` payload.
pub fn extract_next_data_models(
    response: &SourceResponse<'_>,
    max_bytes: usize,
) -> Vec<ModelObservationBundle> {
    let Some(root) = extract_next_data_blob_or_props(response.body, max_bytes) else {
        return Vec::new();
    };
    let mut bundles = Vec::new();
    collect_next_data_models(response, &root, 0, &mut bundles);
    bundles
}

fn extract_next_data_blob_or_props(html: &str, max_bytes: usize) -> Option<serde_json::Value> {
    let root = extract_next_data_block(html, max_bytes)?;
    if let Some(page_props) = root.get("props").and_then(|p| p.get("pageProps")) {
        return Some(page_props.clone());
    }
    Some(root)
}

fn is_json_ld_model_schema_type(type_value: &serde_json::Value) -> bool {
    const MODEL_SCHEMA_TYPES: &[&str] = &[
        "softwareapplication",
        "webapplication",
        "softwaresourcecode",
        "apireference",
        "techarticle",
        "dataset",
        "product",
        "aimodel",
        "mlmodel",
        "model",
    ];

    let matches_type = |raw: &str| {
        let stripped = raw
            .trim()
            .rsplit(['/', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        MODEL_SCHEMA_TYPES.contains(&stripped.as_str())
    };

    match type_value {
        serde_json::Value::String(s) => matches_type(s),
        serde_json::Value::Array(items) => items
            .iter()
            .take(MAX_JSON_WALK_ITEMS)
            .filter_map(|v| v.as_str())
            .any(matches_type),
        _ => false,
    }
}

fn extract_json_string_or_property_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => {
            let trimmed = normalize_whitespace(s);
            (!trimmed.is_empty()).then_some(trimmed)
        }
        serde_json::Value::Object(map) => map
            .get("value")
            .and_then(|v| v.as_str())
            .map(normalize_whitespace)
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn is_safe_explicit_id(candidate: &str) -> bool {
    !candidate.is_empty()
        && candidate.len() <= 128
        && !candidate.contains(char::is_whitespace)
        && !candidate.contains("://")
        && !candidate.starts_with('/')
}

fn collect_json_ld_models(
    response: &SourceResponse<'_>,
    value: &serde_json::Value,
    depth: usize,
    out: &mut Vec<ModelObservationBundle>,
) {
    if depth > MAX_JSON_WALK_DEPTH {
        return;
    }

    match value {
        serde_json::Value::Array(arr) => {
            for item in arr.iter().take(MAX_JSON_WALK_ITEMS) {
                collect_json_ld_models(response, item, depth + 1, out);
            }
        }
        serde_json::Value::Object(map) => {
            let is_model_schema = map.get("@type").is_some_and(is_json_ld_model_schema_type);
            if is_model_schema && let Some(bundle) = parse_json_ld_model_object(response, map) {
                merge_bundles(out, vec![bundle], "JSON-LD schema extraction");
            }

            for child in map.values().take(MAX_JSON_WALK_ITEMS) {
                if matches!(
                    child,
                    serde_json::Value::Object(_) | serde_json::Value::Array(_)
                ) {
                    collect_json_ld_models(response, child, depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_json_ld_model_object(
    response: &SourceResponse<'_>,
    map: &serde_json::Map<String, serde_json::Value>,
) -> Option<ModelObservationBundle> {
    let explicit_id = ["identifier", "modelId", "model_id", "sku"]
        .iter()
        .find_map(|key| {
            map.get(*key)
                .and_then(extract_json_string_or_property_value)
        })
        .filter(|id| is_safe_explicit_id(id));

    let model_id = match explicit_id {
        Some(id) => id,
        None => ["name", "slug"]
            .iter()
            .find_map(|key| map.get(*key).and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| looks_like_model_id(s))?
            .to_string(),
    };

    let conf = confidence_for_authority(response.source.authority);
    let mut bundle = new_bundle(response, model_id.clone());

    if let Some(name) = map
        .get("name")
        .or_else(|| map.get("headline"))
        .and_then(|v| v.as_str())
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
    {
        bundle.display_name = Some(make_observed_field(
            response,
            FieldState::Known(name.clone()),
            Some(&name),
            conf,
            None,
        ));
    }

    if let Some(alt) = map.get("alternateName") {
        let alts: Vec<String> = match alt {
            serde_json::Value::String(s) => vec![normalize_whitespace(s)],
            serde_json::Value::Array(arr) => arr
                .iter()
                .take(MAX_JSON_WALK_ITEMS)
                .filter_map(|v| v.as_str())
                .map(normalize_whitespace)
                .collect(),
            _ => Vec::new(),
        };
        for alias in alts {
            if !alias.is_empty() && alias != model_id {
                bundle.aliases.push(make_observed_field(
                    response,
                    FieldState::Known(alias.clone()),
                    Some(&alias),
                    conf,
                    None,
                ));
            }
        }
    }

    if let Some(release_date) = map
        .get("datePublished")
        .or_else(|| map.get("releaseDate"))
        .and_then(|v| v.as_str())
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
    {
        bundle.release_date = Some(make_observed_field(
            response,
            FieldState::Known(release_date.clone()),
            Some(&release_date),
            conf,
            None,
        ));
    }

    if let Some(family) = map.get("isPartOf").and_then(|v| match v {
        serde_json::Value::String(s) => Some(normalize_whitespace(s)),
        serde_json::Value::Object(obj) => obj
            .get("name")
            .and_then(|n| n.as_str())
            .map(normalize_whitespace),
        _ => None,
    }) && !family.is_empty()
    {
        bundle.model_family = Some(make_observed_field(
            response,
            FieldState::Known(family.clone()),
            Some(&family),
            conf,
            None,
        ));
    }

    if let Some(tokens) = map
        .get("contextWindow")
        .or_else(|| map.get("context_window"))
        .or_else(|| map.get("inputTokenLimit"))
        .and_then(parse_json_token_value)
    {
        let raw = tokens.to_string();
        bundle.context_window = Some(make_observed_field(
            response,
            FieldState::Known(tokens),
            Some(&raw),
            conf,
            None,
        ));
    }

    if let Some(tokens) = map
        .get("maxOutputTokens")
        .or_else(|| map.get("max_output_tokens"))
        .or_else(|| map.get("outputTokenLimit"))
        .and_then(parse_json_token_value)
    {
        let raw = tokens.to_string();
        bundle.max_output_tokens = Some(make_observed_field(
            response,
            FieldState::Known(tokens),
            Some(&raw),
            conf,
            None,
        ));
    }

    if let Some(creator) = map
        .get("creator")
        .or_else(|| map.get("author"))
        .or_else(|| map.get("publisher"))
        .and_then(|v| match v {
            serde_json::Value::String(s) => Some(normalize_whitespace(s)),
            serde_json::Value::Object(obj) => obj
                .get("name")
                .and_then(|n| n.as_str())
                .map(normalize_whitespace),
            _ => None,
        })
        .filter(|s| !s.is_empty())
    {
        bundle.creator_attribution = Some(make_observed_field(
            response,
            FieldState::Known(CreatorAttribution {
                claimed_creator: creator.clone(),
                authority: response.source.authority,
                evidence_url: effective_source_url(response).to_string(),
                note: Some("extracted from JSON-LD schema metadata".to_string()),
            }),
            Some(&creator),
            conf,
            None,
        ));
    }

    if let Some(offers) = map.get("offers") {
        let excerpt = serde_json::to_string(offers).unwrap_or_default();
        let reason =
            "JSON-LD offer requires explicit token/modality unit and ISO currency; pricing treated as unknown"
                .to_string();
        push_unsupported_if_absent(
            &mut bundle.unsupported_fields,
            FieldCapability::Pricing,
            reason.clone(),
        );
        bundle.pricing_dimensions.push(make_observed_field(
            response,
            FieldState::Unknown,
            Some(&excerpt),
            conf,
            Some(reason),
        ));
    }

    finalize_bundle_unsupported(&mut bundle, "JSON-LD schema extraction");
    Some(bundle)
}

fn parse_json_token_value(v: &serde_json::Value) -> Option<u64> {
    match v {
        serde_json::Value::Number(n) => n.as_u64().filter(|&x| x > 0),
        serde_json::Value::String(s) => parse_token_count(s),
        _ => None,
    }
}

fn collect_next_data_models(
    response: &SourceResponse<'_>,
    value: &serde_json::Value,
    depth: usize,
    out: &mut Vec<ModelObservationBundle>,
) {
    if depth > MAX_JSON_WALK_DEPTH {
        return;
    }

    match value {
        serde_json::Value::Array(arr) => {
            for item in arr.iter().take(MAX_JSON_WALK_ITEMS) {
                collect_next_data_models(response, item, depth + 1, out);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(bundle) = parse_next_data_model_object(response, map) {
                merge_bundles(out, vec![bundle], "Next.js __NEXT_DATA__ extraction");
            }
            for child in map.values().take(MAX_JSON_WALK_ITEMS) {
                if matches!(
                    child,
                    serde_json::Value::Object(_) | serde_json::Value::Array(_)
                ) {
                    collect_next_data_models(response, child, depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_next_data_model_object(
    response: &SourceResponse<'_>,
    map: &serde_json::Map<String, serde_json::Value>,
) -> Option<ModelObservationBundle> {
    const STRICT_ID_KEYS: &[&str] = &[
        "model_id", "modelId", "api_id", "apiId", "api_name", "apiName",
    ];
    const GENERIC_ID_KEYS: &[&str] = &["id", "slug", "model", "identifier"];
    const SPEC_SIBLING_KEYS: &[&str] = &[
        "contextWindow",
        "context_window",
        "maxInputTokens",
        "max_input_tokens",
        "inputTokenLimit",
        "maxOutputTokens",
        "max_output_tokens",
        "outputTokenLimit",
        "displayName",
        "display_name",
        "modelFamily",
        "model_family",
        "modalities",
        "capabilities",
    ];

    let strict_id = STRICT_ID_KEYS
        .iter()
        .find_map(|key| map.get(*key).and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| looks_like_model_id(s) || is_safe_explicit_id(s));

    let has_spec_sibling = SPEC_SIBLING_KEYS.iter().any(|k| map.contains_key(*k));
    let model_id = match strict_id {
        Some(id) => id.to_string(),
        None if has_spec_sibling => GENERIC_ID_KEYS
            .iter()
            .find_map(|key| map.get(*key).and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| looks_like_model_id(s))?
            .to_string(),
        None => return None,
    };

    let conf = inferred_confidence_for_authority(response.source.authority);
    let mut bundle = new_bundle(response, model_id);

    if let Some(display_name) = ["displayName", "display_name", "name", "title"]
        .iter()
        .find_map(|k| map.get(*k).and_then(|v| v.as_str()))
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty() && s != &bundle.model_id)
    {
        bundle.display_name = Some(make_observed_field(
            response,
            FieldState::Known(display_name.clone()),
            Some(&display_name),
            conf,
            None,
        ));
    }

    if let Some(family) = ["modelFamily", "model_family", "family"]
        .iter()
        .find_map(|k| map.get(*k).and_then(|v| v.as_str()))
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
    {
        bundle.model_family = Some(make_observed_field(
            response,
            FieldState::Known(family.clone()),
            Some(&family),
            conf,
            None,
        ));
    }

    if let Some(tokens) = [
        "contextWindow",
        "context_window",
        "maxInputTokens",
        "max_input_tokens",
        "inputTokenLimit",
    ]
    .iter()
    .find_map(|k| map.get(*k).and_then(parse_json_token_value))
    {
        let raw = tokens.to_string();
        bundle.context_window = Some(make_observed_field(
            response,
            FieldState::Known(tokens),
            Some(&raw),
            conf,
            None,
        ));
    }

    if let Some(tokens) = ["maxOutputTokens", "max_output_tokens", "outputTokenLimit"]
        .iter()
        .find_map(|k| map.get(*k).and_then(parse_json_token_value))
    {
        let raw = tokens.to_string();
        bundle.max_output_tokens = Some(make_observed_field(
            response,
            FieldState::Known(tokens),
            Some(&raw),
            conf,
            None,
        ));
    }

    if let Some(release_date) = ["releaseDate", "release_date"]
        .iter()
        .find_map(|k| map.get(*k).and_then(|v| v.as_str()))
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
    {
        bundle.release_date = Some(make_observed_field(
            response,
            FieldState::Known(release_date.clone()),
            Some(&release_date),
            conf,
            None,
        ));
    }

    finalize_bundle_unsupported(&mut bundle, "Next.js __NEXT_DATA__ extraction");
    Some(bundle)
}

// ── 2. HTML Feature-Matrix & Definition-List / Spec-Card Extraction ───────────

/// Extracts `ModelObservationBundle`s from `Feature | Model A | Model B` HTML comparison tables.
///
/// Each model column must declare an explicit API/Model ID row to produce a bundle;
/// display names alone never synthesize model IDs.
pub fn extract_html_feature_matrix(
    response: &SourceResponse<'_>,
    options: &FeatureMatrixOptions,
) -> Vec<ModelObservationBundle> {
    let doc = Html::parse_document(response.body);
    let table_sel = Selector::parse("table").expect("valid static table selector");
    let thead_tr_sel = Selector::parse("thead tr").expect("valid static thead tr selector");
    let tr_sel = Selector::parse("tr").expect("valid static tr selector");
    let tbody_tr_sel = Selector::parse("tbody tr").expect("valid static tbody tr selector");
    let th_sel = Selector::parse("th, td").expect("valid static th, td selector");
    let cell_sel = Selector::parse("th, td").expect("valid static th, td selector");
    let code_sel = Selector::parse("code").expect("valid static code selector");

    let conf = confidence_for_authority(response.source.authority);
    let mut results: Vec<ModelObservationBundle> = Vec::new();

    for table in doc.select(&table_sel) {
        let mut header_from_thead = true;
        let header_row = match table.select(&thead_tr_sel).last() {
            Some(r) => r,
            None => {
                header_from_thead = false;
                match table.select(&tr_sel).next() {
                    Some(r) => r,
                    None => continue,
                }
            }
        };

        let headers: Vec<String> = header_row
            .select(&th_sel)
            .map(|cell| normalize_whitespace(&cell.text().collect::<String>()))
            .collect();

        if headers.len() < 2 || headers.len() > MAX_TABLE_COLS + 1 {
            continue;
        }

        let first_header_lower = headers[0].to_ascii_lowercase();
        let header_matches = options.feature_header_hints.is_empty()
            || options
                .feature_header_hints
                .iter()
                .any(|hint| first_header_lower.contains(&hint.to_ascii_lowercase()));
        if !header_matches {
            continue;
        }

        let n_models = headers.len() - 1;
        let mut columns: Vec<MatrixColumnAccumulator> = (0..n_models)
            .map(|i| MatrixColumnAccumulator::new(headers[i + 1].clone()))
            .collect();

        let body_rows: Vec<ElementRef<'_>> = {
            let tbody_rows: Vec<_> = table.select(&tbody_tr_sel).take(MAX_TABLE_ROWS).collect();
            if !tbody_rows.is_empty() {
                tbody_rows
            } else {
                let skip = usize::from(!header_from_thead);
                table
                    .select(&tr_sel)
                    .skip(skip)
                    .take(MAX_TABLE_ROWS)
                    .collect()
            }
        };

        for row in body_rows {
            let cells: Vec<ElementRef<'_>> = row.select(&cell_sel).collect();
            if cells.len() < 2 {
                continue;
            }
            let label_raw = cells[0].text().collect::<String>();
            let label = normalize_whitespace(&label_raw).to_ascii_lowercase();
            if label.is_empty() {
                continue;
            }

            for (i, cell_el) in cells.iter().skip(1).enumerate() {
                if i >= n_models {
                    break;
                }
                let raw_cell_text = cell_el.text().collect::<String>();
                let cell_norm = normalize_whitespace(&raw_cell_text);
                if cell_norm.is_empty() {
                    continue;
                }

                let code_tokens: Vec<String> = cell_el
                    .select(&code_sel)
                    .map(|c| normalize_whitespace(&c.text().collect::<String>()))
                    .filter(|s| !s.is_empty())
                    .collect();

                apply_matrix_cell(
                    response,
                    options,
                    conf,
                    &label,
                    &raw_cell_text,
                    &cell_norm,
                    &code_tokens,
                    &mut columns[i],
                );
            }
        }

        let mut table_bundles = Vec::new();
        for col in columns {
            if let Some(bundle) = col.into_bundle(response, conf) {
                table_bundles.push(bundle);
            }
        }
        merge_bundles(
            &mut results,
            table_bundles,
            "HTML feature matrix extraction",
        );
    }

    results
}

struct MatrixColumnAccumulator {
    display_name: String,
    model_id: Option<String>,
    aliases: Vec<ObservedField<String>>,
    context_window: Option<ObservedField<u64>>,
    max_output_tokens: Option<ObservedField<u64>>,
    lifecycle_status: Option<ObservedField<ObservedLifecycle>>,
    release_date: Option<ObservedField<String>>,
    deprecation_date: Option<ObservedField<String>>,
    sunset_date: Option<ObservedField<String>>,
    modalities: Option<ObservedField<ObservedModalities>>,
    capabilities: Vec<ObservedField<(String, bool)>>,
    pricing_dimensions: Vec<ObservedField<PricingDimensionObservation>>,
    pricing_unsupported_reason: Option<String>,
}

impl MatrixColumnAccumulator {
    fn new(display_name: String) -> Self {
        Self {
            display_name,
            model_id: None,
            aliases: Vec::new(),
            context_window: None,
            max_output_tokens: None,
            lifecycle_status: None,
            release_date: None,
            deprecation_date: None,
            sunset_date: None,
            modalities: None,
            capabilities: Vec::new(),
            pricing_dimensions: Vec::new(),
            pricing_unsupported_reason: None,
        }
    }

    fn into_bundle(
        self,
        response: &SourceResponse<'_>,
        conf: Confidence,
    ) -> Option<ModelObservationBundle> {
        let model_id = self.model_id?;
        if model_id.is_empty() || is_placeholder_value(&model_id) {
            return None;
        }

        let mut bundle = new_bundle(response, model_id);
        if !self.display_name.is_empty() && !is_placeholder_value(&self.display_name) {
            bundle.display_name = Some(make_observed_field(
                response,
                FieldState::Known(self.display_name.clone()),
                Some(&self.display_name),
                conf,
                None,
            ));
        }
        bundle.aliases = self.aliases;
        bundle.context_window = self.context_window;
        bundle.max_output_tokens = self.max_output_tokens;
        bundle.lifecycle_status = self.lifecycle_status;
        bundle.release_date = self.release_date;
        bundle.deprecation_date = self.deprecation_date;
        bundle.sunset_date = self.sunset_date;
        bundle.modalities = self.modalities;
        bundle.capabilities = self.capabilities;
        bundle.pricing_dimensions = self.pricing_dimensions;
        if let Some(reason) = self.pricing_unsupported_reason {
            push_unsupported_if_absent(
                &mut bundle.unsupported_fields,
                FieldCapability::Pricing,
                reason,
            );
        }

        finalize_bundle_unsupported(&mut bundle, "HTML feature matrix extraction");
        Some(bundle)
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_matrix_cell(
    response: &SourceResponse<'_>,
    options: &FeatureMatrixOptions,
    conf: Confidence,
    label: &str,
    raw_cell_text: &str,
    cell_norm: &str,
    code_tokens: &[String],
    col: &mut MatrixColumnAccumulator,
) {
    if is_placeholder_value(cell_norm) {
        return;
    }

    if is_model_id_label(label) {
        let candidate_id = code_tokens
            .first()
            .cloned()
            .or_else(|| extract_primary_id_token(cell_norm));
        if let Some(id) = candidate_id
            && col.model_id.is_none()
        {
            col.model_id = Some(id.clone());
            for extra in code_tokens.iter().skip(1) {
                if extra != &id && is_safe_explicit_id(extra) {
                    col.aliases.push(make_observed_field(
                        response,
                        FieldState::Known(extra.clone()),
                        Some(cell_norm),
                        conf,
                        None,
                    ));
                }
            }
        }
        return;
    }

    if is_context_window_label(label) {
        if col.context_window.is_none() {
            col.context_window = Some(match parse_token_count(cell_norm) {
                Some(tokens) => make_observed_field(
                    response,
                    FieldState::Known(tokens),
                    Some(cell_norm),
                    conf,
                    None,
                ),
                None => make_observed_field(
                    response,
                    FieldState::Unknown,
                    Some(cell_norm),
                    conf,
                    Some("could not parse context_window token count from cell".to_string()),
                ),
            });
        }
        return;
    }

    if is_max_output_label(label) {
        if col.max_output_tokens.is_none() {
            col.max_output_tokens = Some(match parse_token_count(cell_norm) {
                Some(tokens) => make_observed_field(
                    response,
                    FieldState::Known(tokens),
                    Some(cell_norm),
                    conf,
                    None,
                ),
                None => make_observed_field(
                    response,
                    FieldState::Unknown,
                    Some(cell_norm),
                    conf,
                    Some("could not parse max_output_tokens from cell".to_string()),
                ),
            });
        }
        return;
    }

    if label.contains("pricing") || label.contains("price") || label.contains("cost") {
        let (dims, reason) = parse_explicit_token_pricing(
            raw_cell_text,
            cell_norm,
            &response.source.provider_id,
            options.default_dollar_currency.as_deref(),
            response,
            conf,
        );
        if !dims.is_empty() {
            col.pricing_dimensions.extend(dims);
        }
        if let Some(r) = reason {
            col.pricing_unsupported_reason = Some(r);
        }
        return;
    }

    if label.contains("release date") {
        if col.release_date.is_none() {
            col.release_date = Some(make_observed_field(
                response,
                FieldState::Known(cell_norm.to_string()),
                Some(cell_norm),
                conf,
                None,
            ));
        }
        return;
    }

    if label.contains("deprecation") {
        if col.deprecation_date.is_none() {
            col.deprecation_date = Some(make_observed_field(
                response,
                FieldState::Known(cell_norm.to_string()),
                Some(cell_norm),
                conf,
                None,
            ));
        }
        return;
    }

    if label.contains("sunset") || label.contains("retirement") {
        if col.sunset_date.is_none() {
            col.sunset_date = Some(make_observed_field(
                response,
                FieldState::Known(cell_norm.to_string()),
                Some(cell_norm),
                conf,
                None,
            ));
        }
        return;
    }

    if label.contains("lifecycle") || label == "status" || label.contains("model status") {
        if let Some(status) = parse_explicit_lifecycle(cell_norm) {
            col.lifecycle_status = Some(make_observed_field(
                response,
                FieldState::Known(status),
                Some(cell_norm),
                conf,
                None,
            ));
        }
        return;
    }

    if label.contains("input modalit") || label.contains("output modalit") {
        let parsed = parse_modalities_from_kv(label, cell_norm);
        if let Some((is_output, list)) = parsed {
            let mut mods = col
                .modalities
                .as_ref()
                .and_then(|f| f.state.as_known().cloned())
                .unwrap_or_default();
            if is_output {
                for m in list {
                    if !mods.output.contains(&m) {
                        mods.output.push(m);
                    }
                }
            } else {
                for m in list {
                    if !mods.input.contains(&m) {
                        mods.input.push(m);
                    }
                }
            }
            col.modalities = Some(make_observed_field(
                response,
                FieldState::Known(mods),
                Some(cell_norm),
                conf,
                None,
            ));
        }
        return;
    }

    if let Some((cap_name, supported)) = parse_capability_row(label, cell_norm) {
        let already = col
            .capabilities
            .iter()
            .any(|f| f.state.as_known().is_some_and(|(n, _)| n == cap_name));
        if !already {
            col.capabilities.push(make_observed_field(
                response,
                FieldState::Known((cap_name.to_string(), supported)),
                Some(cell_norm),
                conf,
                None,
            ));
        }
    }
}

/// Extracts `ModelObservationBundle`s from `<dl>` definition lists and `<section>` key-value
/// spec cards (such as Google Gemini model detail pages with Input/Output token limits).
pub fn extract_definition_list_metadata(
    response: &SourceResponse<'_>,
    model_id_hint: Option<&str>,
) -> Vec<ModelObservationBundle> {
    let doc = Html::parse_document(response.body);
    let dl_sel = Selector::parse("dl").expect("valid static dl selector");
    let dt_dd_sel = Selector::parse("dt, dd").expect("valid static dt, dd selector");
    let section_sel = Selector::parse("section").expect("valid static section selector");
    let label_sel =
        Selector::parse("b, strong, h2, h3, h4, dt").expect("valid static label selector");
    let p_sel = Selector::parse("p, dd, span, code").expect("valid static value selector");

    let conf = confidence_for_authority(response.source.authority);
    let page_h1 = extract_first_h1(&doc);

    let mut per_card_bundles: Vec<ModelObservationBundle> = Vec::new();
    let mut page_kv_pairs: Vec<(String, String)> = Vec::new();

    for dl in doc.select(&dl_sel) {
        let pairs = collect_dl_pairs(dl, &dt_dd_sel);
        if pairs.is_empty() {
            continue;
        }
        let card_explicit_id = pairs
            .iter()
            .find(|(k, _)| is_model_id_label(k))
            .and_then(|(_, v)| extract_primary_id_token(v));

        if let Some(id) = card_explicit_id {
            if let Some(bundle) = build_bundle_from_kv_pairs(
                response,
                &id,
                page_h1.as_deref(),
                &pairs,
                conf,
                "HTML definition-list card extraction",
            ) {
                per_card_bundles.push(bundle);
            }
        } else {
            page_kv_pairs.extend(pairs);
        }
    }

    for section in doc.select(&section_sel) {
        // Skip outer layout <section> wrappers that contain nested <section> or <dl> elements.
        if section.select(&section_sel).nth(1).is_some() || section.select(&dl_sel).next().is_some()
        {
            continue;
        }
        let Some(label_el) = section.select(&label_sel).next() else {
            continue;
        };
        let label = normalize_whitespace(&label_el.text().collect::<String>()).to_ascii_lowercase();
        if label.is_empty() {
            continue;
        }

        let value = section
            .select(&p_sel)
            .map(|el| normalize_whitespace(&el.text().collect::<String>()))
            .find(|txt| !txt.is_empty() && txt.to_ascii_lowercase() != label);

        if let Some(val) = value {
            page_kv_pairs.push((label, val));
        }
    }

    if !page_kv_pairs.is_empty() {
        let explicit_page_id = page_kv_pairs
            .iter()
            .find(|(k, _)| is_model_id_label(k))
            .and_then(|(_, v)| extract_primary_id_token(v));

        let resolved_id = explicit_page_id
            .or_else(|| {
                model_id_hint
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .or_else(|| last_url_segment_as_model_id(effective_source_url(response)));

        if let Some(id) = resolved_id
            && let Some(bundle) = build_bundle_from_kv_pairs(
                response,
                &id,
                page_h1.as_deref(),
                &page_kv_pairs,
                conf,
                "HTML definition-list/section card extraction",
            )
        {
            merge_bundles(
                &mut per_card_bundles,
                vec![bundle],
                "HTML definition-list/section card extraction",
            );
        }
    }

    per_card_bundles
}

fn collect_dl_pairs(dl: ElementRef<'_>, dt_dd_sel: &Selector) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut current_dt: Option<String> = None;
    let mut dd_values: Vec<String> = Vec::new();

    for el in dl.select(dt_dd_sel) {
        let tag = el.value().name();
        let text = normalize_whitespace(&el.text().collect::<String>());
        if tag.eq_ignore_ascii_case("dt") {
            if let Some(dt) = current_dt.take()
                && !dd_values.is_empty()
            {
                pairs.push((dt, dd_values.join(", ")));
            }
            dd_values.clear();
            if !text.is_empty() {
                current_dt = Some(text.to_ascii_lowercase());
            }
        } else if tag.eq_ignore_ascii_case("dd") && !text.is_empty() && current_dt.is_some() {
            dd_values.push(text);
        }
    }

    if let Some(dt) = current_dt
        && !dd_values.is_empty()
    {
        pairs.push((dt, dd_values.join(", ")));
    }

    pairs
}

fn build_bundle_from_kv_pairs(
    response: &SourceResponse<'_>,
    model_id: &str,
    page_h1: Option<&str>,
    pairs: &[(String, String)],
    conf: Confidence,
    context_label: &str,
) -> Option<ModelObservationBundle> {
    if model_id.is_empty() || is_placeholder_value(model_id) {
        return None;
    }

    let mut bundle = new_bundle(response, model_id.to_string());
    let mut observed_any_spec = false;

    for (label, value) in pairs {
        if is_placeholder_value(value) {
            continue;
        }
        if is_context_window_label(label) && bundle.context_window.is_none() {
            if let Some(tokens) = parse_token_count(value) {
                bundle.context_window = Some(make_observed_field(
                    response,
                    FieldState::Known(tokens),
                    Some(value),
                    conf,
                    None,
                ));
                observed_any_spec = true;
            }
        } else if is_max_output_label(label) && bundle.max_output_tokens.is_none() {
            if let Some(tokens) = parse_token_count(value) {
                bundle.max_output_tokens = Some(make_observed_field(
                    response,
                    FieldState::Known(tokens),
                    Some(value),
                    conf,
                    None,
                ));
                observed_any_spec = true;
            }
        } else if (label.contains("display name") || label == "name" || label == "model name")
            && bundle.display_name.is_none()
        {
            bundle.display_name = Some(make_observed_field(
                response,
                FieldState::Known(value.clone()),
                Some(value),
                conf,
                None,
            ));
            observed_any_spec = true;
        } else if (label.contains("model family") || label == "family")
            && bundle.model_family.is_none()
        {
            bundle.model_family = Some(make_observed_field(
                response,
                FieldState::Known(value.clone()),
                Some(value),
                conf,
                None,
            ));
            observed_any_spec = true;
        } else if label.contains("release date") && bundle.release_date.is_none() {
            bundle.release_date = Some(make_observed_field(
                response,
                FieldState::Known(value.clone()),
                Some(value),
                conf,
                None,
            ));
            observed_any_spec = true;
        } else if label.contains("deprecation") && bundle.deprecation_date.is_none() {
            bundle.deprecation_date = Some(make_observed_field(
                response,
                FieldState::Known(value.clone()),
                Some(value),
                conf,
                None,
            ));
            observed_any_spec = true;
        } else if ((label.contains("input") && !label.contains("token"))
            || (label.contains("output") && !label.contains("token"))
            || label.contains("supported data types"))
            && let Some((is_output, list)) = parse_modalities_from_kv(label, value)
        {
            let mut mods = bundle
                .modalities
                .as_ref()
                .and_then(|f| f.state.as_known().cloned())
                .unwrap_or_default();
            if is_output {
                for m in list {
                    if !mods.output.contains(&m) {
                        mods.output.push(m);
                    }
                }
            } else {
                for m in list {
                    if !mods.input.contains(&m) {
                        mods.input.push(m);
                    }
                }
            }
            bundle.modalities = Some(make_observed_field(
                response,
                FieldState::Known(mods),
                Some(value),
                conf,
                None,
            ));
            observed_any_spec = true;
        }
    }

    if bundle.display_name.is_none()
        && let Some(h1) = page_h1
        && !h1.is_empty()
    {
        bundle.display_name = Some(make_observed_field(
            response,
            FieldState::Known(h1.to_string()),
            Some(h1),
            conf,
            None,
        ));
    }

    if !observed_any_spec && bundle.display_name.is_none() {
        return None;
    }

    finalize_bundle_unsupported(&mut bundle, context_label);
    Some(bundle)
}

fn is_placeholder_value(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "" | "-" | "—" | "–" | "n/a" | "na" | "none")
}

fn is_model_id_label(label: &str) -> bool {
    label.contains("api id")
        || label.contains("model id")
        || label.contains("api name")
        || label == "id"
        || label == "identifier"
}

fn is_context_window_label(label: &str) -> bool {
    label.contains("context window")
        || label.contains("input token limit")
        || label.contains("context length")
        || label.contains("max input")
}

fn is_max_output_label(label: &str) -> bool {
    label.contains("max output")
        || label.contains("output token limit")
        || label.contains("max completion")
}

fn extract_primary_id_token(text: &str) -> Option<String> {
    let token = text
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .map(|s| s.trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | '(' | ')')))
        .find(|s| !s.is_empty())?;
    is_safe_explicit_id(token).then(|| token.to_string())
}

fn parse_explicit_lifecycle(text: &str) -> Option<ObservedLifecycle> {
    let lower = text.trim().to_ascii_lowercase();
    if lower.contains("retired") || lower == "sunset" {
        Some(ObservedLifecycle::Retired)
    } else if lower.contains("deprecating") {
        Some(ObservedLifecycle::Deprecating)
    } else if lower.contains("deprecated") {
        Some(ObservedLifecycle::Deprecated)
    } else if lower == "active" || lower == "ga" || lower == "generally available" {
        Some(ObservedLifecycle::Active)
    } else {
        None
    }
}

fn parse_modalities_from_kv(label: &str, value: &str) -> Option<(bool, Vec<String>)> {
    const KNOWN_MODALITIES: &[(&str, &str)] = &[
        ("text", "text"),
        ("image", "image"),
        ("vision", "image"),
        ("audio", "audio"),
        ("video", "video"),
        ("document", "document"),
        ("pdf", "document"),
        ("file", "document"),
    ];

    let is_output = label.contains("output");
    let is_input = label.contains("input") || label.contains("supported data types");
    if !is_output && !is_input {
        return None;
    }

    let lower = value.to_ascii_lowercase();
    let mut found = Vec::new();
    for (needle, canonical) in KNOWN_MODALITIES {
        if lower.contains(needle) && !found.iter().any(|m| m == canonical) {
            found.push((*canonical).to_string());
        }
    }
    (!found.is_empty()).then_some((is_output, found))
}

fn parse_capability_row(label: &str, cell: &str) -> Option<(&'static str, bool)> {
    let cap_name = if label.contains("extended thinking") || label == "thinking" {
        "extended_thinking"
    } else if label.contains("tool use") || label.contains("function calling") {
        "tool_use"
    } else if label.contains("vision") {
        "vision"
    } else if label.contains("batch") {
        "batch_api"
    } else if label.contains("structured output") || label.contains("json mode") {
        "structured_outputs"
    } else {
        return None;
    };

    let lower = cell.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "yes" | "supported" | "available" | "true" | "✓" | "✔"
    ) {
        Some((cap_name, true))
    } else if matches!(
        lower.as_str(),
        "no" | "not supported" | "unsupported" | "unavailable" | "false" | "✗" | "✘"
    ) {
        Some((cap_name, false))
    } else {
        None
    }
}

fn has_input_direction_kw(lower: &str) -> bool {
    lower.contains("input") || lower.contains("prompt")
}

fn has_output_direction_kw(lower: &str) -> bool {
    lower.contains("output") || lower.contains("completion")
}

fn split_multi_direction_pricing_line(raw_line: &str) -> Vec<String> {
    let lower_raw = raw_line.to_ascii_lowercase();
    if !(has_input_direction_kw(&lower_raw) && has_output_direction_kw(&lower_raw)) {
        return vec![raw_line.to_string()];
    }

    for sep in ["; ", " | ", ", ", " / "] {
        if !raw_line.contains(sep) {
            continue;
        }
        let parts: Vec<&str> = raw_line
            .split(sep)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() < 2 {
            continue;
        }
        if sep == " / " {
            let directed_parts = parts
                .iter()
                .filter(|p| {
                    let pl = p.to_ascii_lowercase();
                    has_input_direction_kw(&pl) || has_output_direction_kw(&pl)
                })
                .count();
            if directed_parts < 2 {
                continue;
            }
        }
        return parts.into_iter().map(str::to_string).collect();
    }

    vec![raw_line.to_string()]
}

fn parse_explicit_token_pricing(
    raw_cell_text: &str,
    cell_norm: &str,
    provider_id: &str,
    default_dollar_currency: Option<&str>,
    response: &SourceResponse<'_>,
    conf: Confidence,
) -> (
    Vec<ObservedField<PricingDimensionObservation>>,
    Option<String>,
) {
    let mut dims = Vec::new();
    let mut failure_reasons = Vec::new();

    let mut expanded_lines: Vec<String> = Vec::new();
    for raw_line in raw_cell_text
        .lines()
        .map(normalize_whitespace)
        .filter(|l| !l.is_empty())
    {
        expanded_lines.extend(split_multi_direction_pricing_line(&raw_line));
    }

    for line in expanded_lines {
        let lower = line.to_ascii_lowercase();

        if lower.contains("promo")
            || lower.contains("introductory")
            || lower.contains("trial")
            || lower.contains("discount")
            || lower.contains("% off")
        {
            failure_reasons.push(
                "promotional, introductory, trial, or discounted pricing line requires explicit terms; treated as unknown"
                    .to_string(),
            );
            continue;
        }

        let has_input = has_input_direction_kw(&lower);
        let has_output = has_output_direction_kw(&lower);
        if has_input && has_output {
            failure_reasons.push(
                "pricing segment contains both input and output keywords without an unambiguous delimiter; treated as unknown"
                    .to_string(),
            );
            continue;
        }

        let is_cache_write = lower.contains("cache write")
            || lower.contains("cache creation")
            || lower.contains("caching write");
        let is_cached_read = !is_cache_write
            && (lower.contains("cached")
                || lower.contains("cache read")
                || lower.contains("caching read"));
        let is_batch = lower.contains("batch");

        let direction = if is_cache_write {
            if has_output {
                None
            } else {
                Some((
                    BillingDirection::CachedWrite,
                    BillingMeter::CacheWriteTokens,
                ))
            }
        } else if is_cached_read {
            if has_output {
                Some((
                    BillingDirection::CachedRead,
                    BillingMeter::CachedOutputTokens,
                ))
            } else if has_input || lower.contains("cache read") {
                Some((
                    BillingDirection::CachedRead,
                    BillingMeter::CachedInputTokens,
                ))
            } else {
                None
            }
        } else if is_batch {
            if has_input {
                Some((BillingDirection::Input, BillingMeter::BatchInputTokens))
            } else if has_output {
                Some((BillingDirection::Output, BillingMeter::BatchOutputTokens))
            } else {
                None
            }
        } else if has_input {
            Some((BillingDirection::Input, BillingMeter::InputTokens))
        } else if has_output {
            Some((BillingDirection::Output, BillingMeter::OutputTokens))
        } else {
            None
        };

        let Some((direction, meter)) = direction else {
            failure_reasons.push(
                "pricing line does not explicitly specify input vs output direction".to_string(),
            );
            continue;
        };

        let Some((scale, scale_unit_idx)) = detect_token_scale(&lower) else {
            failure_reasons.push("pricing line lacks explicit per-token scale unit".to_string());
            continue;
        };

        let currency = detect_explicit_currency(&line, default_dollar_currency);
        let Some(iso_code) = currency else {
            failure_reasons.push("pricing line lacks explicit ISO-4217 currency code".to_string());
            continue;
        };

        let Ok(denomination) = Denomination::iso_currency(iso_code) else {
            failure_reasons.push("invalid ISO-4217 currency code in pricing line".to_string());
            continue;
        };

        let amount_slice = &line[..scale_unit_idx.min(line.len())];
        let rate_str = match extract_single_decimal_before_scale(amount_slice) {
            Ok(r) => r,
            Err(reason) => {
                failure_reasons.push(reason.to_string());
                continue;
            }
        };

        let Ok(rate) = ExactDecimal::parse(&rate_str) else {
            failure_reasons.push("pricing rate rejected by ExactDecimal::parse".to_string());
            continue;
        };

        if rate.is_zero() {
            failure_reasons.push(
                "zero rate in pricing table without explicit free-tier state treated as unknown"
                    .to_string(),
            );
            continue;
        }

        let mut qualifiers = BillingQualifiers::default();
        if is_batch {
            qualifiers.billing_mode = Some(BillingMode::Batch);
        }
        if lower.contains("long context") || lower.contains("long-context") {
            qualifiers.tier_name = Some("long_context".to_string());
            qualifiers.notes = Some(line.clone());
        }
        if lower.contains("regional")
            || lower.contains("data residency")
            || lower.contains("us-only")
            || lower.contains("eu-only")
        {
            qualifiers.region = Some(if lower.contains("us-only") {
                "us".to_string()
            } else if lower.contains("eu-only") {
                "eu".to_string()
            } else {
                "regional".to_string()
            });
            if qualifiers.notes.is_none() {
                qualifiers.notes = Some(line.clone());
            }
        }

        let obs = PricingDimensionObservation {
            seller_id: provider_id.to_string(),
            seller_role: None,
            route: None,
            operation: None,
            effective_from: None,
            effective_until: None,
            meter,
            direction,
            modality: PricingModality::Text,
            state: ComponentState::KnownPrice,
            rate: Some(rate),
            denomination: Some(denomination),
            scale: Some(scale),
            qualifiers,
        };

        dims.push(make_observed_field(
            response,
            FieldState::Known(obs),
            Some(&line),
            conf,
            None,
        ));
    }

    if !dims.is_empty() {
        return (dims, None);
    }

    let reason = failure_reasons.into_iter().next().unwrap_or_else(|| {
        "pricing cell could not be resolved into an unambiguous typed pricing dimension".to_string()
    });
    dims.push(make_observed_field(
        response,
        FieldState::Unknown,
        Some(cell_norm),
        conf,
        Some(reason.clone()),
    ));
    (dims, Some(reason))
}

fn detect_token_scale(lower_line: &str) -> Option<(BillingScale, usize)> {
    const MILLION_PATTERNS: &[&str] = &[
        "/mtok",
        "/ mtok",
        "per mtok",
        "/1m tokens",
        "/ 1m tokens",
        "/1m",
        "/ 1m",
        "per 1m tokens",
        "per 1m",
        "per million tokens",
        "per million",
        "/1,000,000",
        "per 1,000,000",
    ];
    for pat in MILLION_PATTERNS {
        if let Some(idx) = lower_line.find(pat) {
            return Some((BillingScale::per_million_tokens(), idx));
        }
    }

    const THOUSAND_PATTERNS: &[&str] = &[
        "/1k tokens",
        "/ 1k tokens",
        "/1k",
        "/ 1k",
        "per 1k tokens",
        "per 1k",
        "per thousand tokens",
        "/1,000",
        "per 1,000",
    ];
    for pat in THOUSAND_PATTERNS {
        if let Some(idx) = lower_line.find(pat) {
            return Some((BillingScale::per_1k_tokens(), idx));
        }
    }

    None
}

fn detect_explicit_currency(line: &str, default_dollar_currency: Option<&str>) -> Option<String> {
    const KNOWN_ISO_CURRENCIES: &[&str] = &[
        "USD", "EUR", "GBP", "JPY", "CNY", "AUD", "CAD", "CHF", "INR", "KRW", "SGD", "HKD", "SEK",
        "NOK", "DKK", "NZD", "BRL", "MXN",
    ];
    for token in line.split(|c: char| !c.is_ascii_alphanumeric()) {
        if KNOWN_ISO_CURRENCIES.contains(&token) {
            return Some(token.to_string());
        }
    }
    if line.contains('$') {
        return default_dollar_currency
            .map(str::trim)
            .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
            .map(str::to_string);
    }
    None
}

fn extract_single_decimal_before_scale(prefix: &str) -> std::result::Result<String, &'static str> {
    let tokens: Vec<&str> = prefix
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|t| !t.is_empty())
        .collect();
    let mut rates: Vec<String> = Vec::new();
    for (idx, tok) in tokens.iter().enumerate() {
        let next_lower = tokens
            .get(idx + 1)
            .map(|n| {
                n.trim_matches(|c: char| !c.is_ascii_alphanumeric())
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        if matches!(
            next_lower.as_str(),
            "token" | "tokens" | "char" | "chars" | "character" | "characters"
        ) {
            continue;
        }
        let cleaned = tok
            .trim_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
            .replace(',', "");
        if !cleaned.is_empty()
            && cleaned.bytes().any(|b| b.is_ascii_digit())
            && cleaned.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            rates.push(cleaned);
        }
    }
    match rates.len() {
        0 => Err("could not extract numeric rate from pricing line"),
        1 => Ok(rates.into_iter().next().expect("checked len == 1")),
        _ => Err(
            "pricing segment contains multiple numeric rates before scale unit; treated as unknown",
        ),
    }
}

// ── 3. Bounded Follow-Link Extractor ──────────────────────────────────────────

/// Extracts bounded follow-up URLs from `html` relative to `base_url` while enforcing
/// same-origin, explicit `allowed_hosts`, no userinfo, and `FollowLinkPolicy` limits.
pub fn extract_bounded_follow_links(
    html: &str,
    base_url: &str,
    policy: &FollowLinkPolicy,
    allowed_hosts: &[String],
) -> Vec<String> {
    let Ok(base) = Url::parse(base_url) else {
        return Vec::new();
    };
    if !matches!(base.scheme(), "http" | "https") {
        return Vec::new();
    }
    let Some(base_host) = base.host_str().map(normalize_host) else {
        return Vec::new();
    };
    if !host_in_allowlist(&base_host, allowed_hosts) {
        return Vec::new();
    }

    let mut base_no_fragment = base.clone();
    base_no_fragment.set_fragment(None);

    match policy {
        FollowLinkPolicy::None => Vec::new(),
        FollowLinkPolicy::SameOriginPathPrefix {
            prefixes,
            max_depth,
            max_follow_urls,
        } => {
            if *max_depth == 0 || *max_follow_urls == 0 || prefixes.is_empty() {
                return Vec::new();
            }
            let cap = (*max_follow_urls).min(MAX_FOLLOW_LINKS_HARD_CAP);
            let doc = Html::parse_document(html);
            let a_sel = Selector::parse("a[href]").expect("valid static a[href] selector");
            let mut seen = HashSet::new();
            let mut links = Vec::new();

            for el in doc.select(&a_sel) {
                if links.len() >= cap {
                    break;
                }
                let Some(href) = el.value().attr("href") else {
                    continue;
                };
                let Some(resolved) =
                    resolve_same_origin_candidate(&base, &base_no_fragment, href, allowed_hosts)
                else {
                    continue;
                };
                let path = resolved.path();
                if !prefixes
                    .iter()
                    .any(|prefix| !prefix.is_empty() && path.starts_with(prefix.as_str()))
                {
                    continue;
                }
                let url_str = resolved.to_string();
                if seen.insert(url_str.clone()) {
                    links.push(url_str);
                }
            }
            links
        }
        FollowLinkPolicy::PaginationNextLink { max_pages } => {
            if *max_pages == 0 {
                return Vec::new();
            }
            let cap = (*max_pages).min(MAX_FOLLOW_LINKS_HARD_CAP);
            let doc = Html::parse_document(html);
            let link_sel =
                Selector::parse("link[href], a[href]").expect("valid static link/a[href] selector");
            let mut seen = HashSet::new();
            let mut links = Vec::new();

            for el in doc.select(&link_sel) {
                if links.len() >= cap {
                    break;
                }
                if !is_pagination_next_element(&el) {
                    continue;
                }
                let Some(href) = el.value().attr("href") else {
                    continue;
                };
                let Some(resolved) =
                    resolve_same_origin_candidate(&base, &base_no_fragment, href, allowed_hosts)
                else {
                    continue;
                };
                let url_str = resolved.to_string();
                if seen.insert(url_str.clone()) {
                    links.push(url_str);
                }
            }
            links
        }
    }
}

fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn host_in_allowlist(host: &str, allowed_hosts: &[String]) -> bool {
    if allowed_hosts.is_empty() {
        return true;
    }
    let normalized = normalize_host(host);
    allowed_hosts
        .iter()
        .any(|allowed| normalize_host(allowed) == normalized)
}

fn resolve_same_origin_candidate(
    base: &Url,
    base_no_fragment: &Url,
    href: &str,
    allowed_hosts: &[String],
) -> Option<Url> {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let mut candidate = base.join(trimmed).ok()?;
    if candidate.scheme() != base.scheme() {
        return None;
    }
    if !candidate.username().is_empty() || candidate.password().is_some() {
        return None;
    }

    let base_host = normalize_host(base.host_str()?);
    let cand_host = normalize_host(candidate.host_str()?);
    if cand_host != base_host {
        return None;
    }
    if candidate.port_or_known_default() != base.port_or_known_default() {
        return None;
    }
    if !host_in_allowlist(&cand_host, allowed_hosts) {
        return None;
    }

    candidate.set_fragment(None);
    if candidate.path().trim_end_matches('/') == base_no_fragment.path().trim_end_matches('/')
        && candidate.query() == base_no_fragment.query()
    {
        return None;
    }

    Some(candidate)
}

fn is_pagination_next_element(el: &ElementRef<'_>) -> bool {
    if let Some(rel) = el.value().attr("rel")
        && rel
            .split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case("next"))
    {
        return true;
    }

    if el.value().name().eq_ignore_ascii_case("link") {
        return false;
    }

    if let Some(aria_label) = el.value().attr("aria-label") {
        let lower = normalize_whitespace(aria_label).to_ascii_lowercase();
        if lower == "next" || lower == "next page" || lower.starts_with("next ") {
            return true;
        }
    }

    let text = normalize_whitespace(&el.text().collect::<String>()).to_ascii_lowercase();
    matches!(
        text.as_str(),
        "next" | "next page" | "next ›" | "next »" | ">" | "»"
    )
}

fn url_path(raw_url: &str) -> Option<String> {
    Url::parse(raw_url).ok().map(|u| u.path().to_string())
}

fn last_url_segment_as_model_id(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    last_path_segment(parsed.path())
}

fn last_path_segment(path: &str) -> Option<String> {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

// ── 3b. Reusable Markdown & llms.txt Extractors ─────────────────────────────

/// Extracts bounded same-origin / allowed-host links from an `llms.txt` index.
pub fn extract_llms_txt_links(
    body: &str,
    base_url: &str,
    allowed_hosts: &[String],
    required_substrings: &[&str],
    max_urls: usize,
) -> Vec<String> {
    if max_urls == 0 {
        return Vec::new();
    }
    let Ok(base) = Url::parse(base_url) else {
        return Vec::new();
    };
    let mut allowed_set: HashSet<String> = allowed_hosts
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    if allowed_set.is_empty()
        && let Some(h) = base.host_str()
    {
        allowed_set.insert(h.to_ascii_lowercase());
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for line in body.lines() {
        let mut rest = line;
        while let Some(open) = rest.find("](") {
            let after = &rest[open + 2..];
            let Some(close) = after.find(')') else {
                break;
            };
            let raw_target = after[..close].trim();
            rest = &after[close + 1..];
            push_llms_link(
                raw_target,
                &base,
                &allowed_set,
                required_substrings,
                max_urls,
                &mut seen,
                &mut out,
            );
            if out.len() >= max_urls {
                return out;
            }
        }

        for token in line.split_whitespace() {
            let trimmed = token.trim_matches(|c: char| {
                matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '"')
            });
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                push_llms_link(
                    trimmed,
                    &base,
                    &allowed_set,
                    required_substrings,
                    max_urls,
                    &mut seen,
                    &mut out,
                );
                if out.len() >= max_urls {
                    return out;
                }
            }
        }
    }

    out
}

fn push_llms_link(
    raw: &str,
    base: &Url,
    allowed_hosts: &HashSet<String>,
    required_substrings: &[&str],
    max_urls: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    if out.len() >= max_urls || raw.is_empty() || raw.starts_with('#') {
        return;
    }
    let Ok(mut parsed) = base.join(raw) else {
        return;
    };
    if !matches!(parsed.scheme(), "https" | "http")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return;
    }
    parsed.set_fragment(None);
    let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
        return;
    };
    if !allowed_hosts.contains(&host) {
        return;
    }
    let full = parsed.to_string();
    if !required_substrings.is_empty() && !required_substrings.iter().any(|sub| full.contains(sub))
    {
        return;
    }
    if seen.insert(full.clone()) {
        out.push(full);
    }
}

/// Extracts backticked or bolded model-ID candidates from Markdown documentation.
pub fn extract_markdown_code_model_ids(body: &str, allowed_prefixes: &[&str]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push_token = |raw: &str| {
        let candidate = raw
            .trim()
            .trim_matches(|c: char| matches!(c, '`' | '*' | ',' | ';' | ')' | '(' | '"' | '\''))
            .to_ascii_lowercase();
        if candidate.is_empty() || !looks_like_model_id(&candidate) {
            return;
        }
        if !allowed_prefixes.is_empty()
            && !allowed_prefixes.iter().any(|p| candidate.starts_with(p))
        {
            return;
        }
        if seen.insert(candidate.clone()) {
            out.push(candidate);
        }
    };

    for line in body.lines() {
        let mut rest = line;
        while let Some(start) = rest.find('`') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('`') else {
                break;
            };
            let span = &after[..end];
            rest = &after[end + 1..];
            for tok in span.split_whitespace() {
                push_token(tok);
            }
        }
        let mut bold_rest = line;
        while let Some(start) = bold_rest.find("**") {
            let after = &bold_rest[start + 2..];
            let Some(end) = after.find("**") else {
                break;
            };
            let span = &after[..end];
            bold_rest = &after[end + 2..];
            for tok in span.split_whitespace() {
                push_token(tok);
            }
        }
    }
    out
}

fn strip_markdown_cell(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    while let (Some(open_b), Some(mid)) = (s.find('['), s.find("](")) {
        if mid > open_b
            && let Some(rel_close) = s[mid + 2..].find(')')
        {
            let label = s[open_b + 1..mid].to_string();
            let end = mid + 2 + rel_close + 1;
            s.replace_range(open_b..end, &label);
        } else {
            break;
        }
    }
    normalize_whitespace(&s.replace('`', "").replace("**", ""))
}

fn is_markdown_separator_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty() && t.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
        })
}

fn split_markdown_table_row(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') || !trimmed.contains('|') {
        return None;
    }
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let cells: Vec<String> = inner.split('|').map(strip_markdown_cell).collect();
    if cells.len() < 2 { None } else { Some(cells) }
}

/// Extracts `ModelObservationBundle`s from Markdown GFM tables (supporting both
/// transposed `| Feature | Model A | Model B |` matrices and row-per-model tables).
pub fn extract_markdown_table_models(
    response: &SourceResponse<'_>,
    options: &FeatureMatrixOptions,
) -> Vec<ModelObservationBundle> {
    let lines: Vec<&str> = response.body.lines().collect();
    let mut out = Vec::new();
    let conf = confidence_for_authority(response.source.authority);
    let mut i = 0;

    while i + 2 < lines.len() {
        let Some(headers) = split_markdown_table_row(lines[i]) else {
            i += 1;
            continue;
        };
        let Some(sep) = split_markdown_table_row(lines[i + 1]) else {
            i += 1;
            continue;
        };
        if !is_markdown_separator_row(&sep) {
            i += 1;
            continue;
        }

        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut j = i + 2;
        while j < lines.len() && rows.len() < MAX_TABLE_ROWS {
            let Some(cells) = split_markdown_table_row(lines[j]) else {
                break;
            };
            rows.push(cells);
            j += 1;
        }
        i = j;

        if rows.is_empty() {
            continue;
        }

        let first_hdr = headers[0].to_ascii_lowercase();
        let is_transposed = first_hdr.is_empty()
            || options
                .feature_header_hints
                .iter()
                .any(|h| first_hdr.contains(&h.to_ascii_lowercase()));

        if is_transposed {
            let n_models = (headers.len() - 1).min(MAX_TABLE_COLS);
            let mut kv_by_col: Vec<Vec<(String, String)>> = vec![Vec::new(); n_models];
            for row in &rows {
                if row.is_empty() {
                    continue;
                }
                let label = row[0].to_ascii_lowercase();
                for col_idx in 0..n_models {
                    if let Some(val) = row.get(col_idx + 1)
                        && !val.is_empty()
                    {
                        kv_by_col[col_idx].push((label.clone(), val.clone()));
                    }
                }
            }
            for (col_idx, pairs) in kv_by_col.into_iter().enumerate() {
                let explicit_id = pairs
                    .iter()
                    .find(|(k, _)| is_model_id_label(k))
                    .and_then(|(_, v)| extract_primary_id_token(v));
                let Some(model_id) = explicit_id else {
                    continue;
                };
                if let Some(bundle) = build_bundle_from_kv_pairs_with_options(
                    response,
                    &model_id,
                    Some(&headers[col_idx + 1]),
                    &pairs,
                    conf,
                    "Markdown feature matrix extraction",
                    options,
                ) {
                    merge_bundles(&mut out, vec![bundle], "Markdown feature matrix extraction");
                }
            }
        } else {
            let col_headers: Vec<String> = headers.iter().map(|h| h.to_ascii_lowercase()).collect();
            let id_col = col_headers.iter().position(|h| is_model_id_label(h));
            if let Some(id_idx) = id_col {
                for row in &rows {
                    let Some(raw_id) = row.get(id_idx) else {
                        continue;
                    };
                    let Some(model_id) = extract_primary_id_token(raw_id) else {
                        continue;
                    };
                    let mut pairs = Vec::new();
                    for (c_idx, val) in row.iter().enumerate() {
                        if c_idx != id_idx
                            && let Some(h) = col_headers.get(c_idx)
                            && !val.is_empty()
                        {
                            pairs.push((h.clone(), val.clone()));
                        }
                    }
                    if let Some(bundle) = build_bundle_from_kv_pairs_with_options(
                        response,
                        &model_id,
                        None,
                        &pairs,
                        conf,
                        "Markdown model table extraction",
                        options,
                    ) {
                        merge_bundles(&mut out, vec![bundle], "Markdown model table extraction");
                    }
                }
            }
        }
    }

    out
}

fn build_bundle_from_kv_pairs_with_options(
    response: &SourceResponse<'_>,
    model_id: &str,
    display_name_hint: Option<&str>,
    pairs: &[(String, String)],
    conf: Confidence,
    context_label: &str,
    options: &FeatureMatrixOptions,
) -> Option<ModelObservationBundle> {
    let mut bundle = build_bundle_from_kv_pairs(
        response,
        model_id,
        display_name_hint,
        pairs,
        conf,
        context_label,
    )?;
    if bundle.pricing_dimensions.is_empty()
        && let Some((_, price_val)) = pairs
            .iter()
            .find(|(k, _)| k.contains("pricing") || k.contains("price"))
    {
        let (dims, _) = parse_explicit_token_pricing(
            price_val,
            price_val,
            &response.source.provider_id,
            options.default_dollar_currency.as_deref(),
            response,
            conf,
        );
        if dims.iter().any(|d| matches!(d.state, FieldState::Known(_))) {
            bundle.pricing_dimensions = dims;
            bundle.unsupported_fields.clear();
            finalize_bundle_unsupported(&mut bundle, context_label);
        }
    }
    Some(bundle)
}

// ── 4. Representative Proof ProviderSourceAdapters ─────────────────────────────

/// Structured documentation proof adapter for Anthropic's public model comparison matrix.
pub struct AnthropicDocsAdapter;

impl AnthropicDocsAdapter {
    pub const START_URL: &'static str = "https://platform.claude.com/docs/en/models/overview.md";
    pub const DEPRECATIONS_URL: &'static str =
        "https://platform.claude.com/docs/en/about-claude/model-deprecations.md";

    pub fn source_descriptor() -> SourceDescriptor {
        SourceDescriptor {
            source_id: "anthropic_docs_models_overview".to_string(),
            provider_id: "anthropic".to_string(),
            url: Self::START_URL.to_string(),
            kind: SourceKind::StructuredDocs,
            declared_capabilities: vec![
                FieldCapability::ModelId,
                FieldCapability::DisplayName,
                FieldCapability::ContextWindow,
                FieldCapability::MaxOutputTokens,
                FieldCapability::Capabilities,
                FieldCapability::Modalities,
                FieldCapability::Pricing,
            ],
            authority: SourceAuthority::FirstPartyCreator,
            parser_id: "structured_docs_anthropic".to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec!["platform.claude.com".to_string()],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
            follow_policy: FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: vec!["/docs/en/models/".to_string()],
                max_depth: 1,
                max_follow_urls: 20,
            },
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        }
    }

    pub fn deprecations_descriptor() -> SourceDescriptor {
        SourceDescriptor {
            source_id: "anthropic_docs_deprecations".to_string(),
            provider_id: "anthropic".to_string(),
            url: Self::DEPRECATIONS_URL.to_string(),
            kind: SourceKind::OfficialChangelog,
            declared_capabilities: vec![
                FieldCapability::ModelId,
                FieldCapability::LifecycleStatus,
                FieldCapability::SunsetDate,
                FieldCapability::Replacement,
            ],
            authority: SourceAuthority::FirstPartyCreator,
            parser_id: "structured_docs_anthropic".to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec!["platform.claude.com".to_string()],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::LifecycleChangelog,
            follow_policy: FollowLinkPolicy::None,
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        }
    }
}

impl ProviderSourceAdapter for AnthropicDocsAdapter {
    fn adapter_id(&self) -> &str {
        "anthropic_docs"
    }

    fn provider_id(&self) -> &str {
        "anthropic"
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        vec![Self::source_descriptor(), Self::deprecations_descriptor()]
    }

    async fn extract(
        &self,
        response: &SourceResponse<'_>,
    ) -> anyhow::Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "Anthropic docs response returned non-success HTTP status {}",
                    response.status_code
                )),
            );
        }

        let matrix_opts = FeatureMatrixOptions {
            default_dollar_currency: Some("USD".to_string()),
            ..Default::default()
        };
        let mut observations = extract_markdown_table_models(response, &matrix_opts);
        let html_matrix = extract_html_feature_matrix(response, &matrix_opts);
        merge_bundles(
            &mut observations,
            html_matrix,
            "Anthropic structured docs extraction",
        );
        let json_ld = extract_json_ld_models(response, DEFAULT_MAX_JSON_LD_BLOCKS);
        merge_bundles(
            &mut observations,
            json_ld,
            "Anthropic structured docs extraction",
        );

        let url = effective_source_url(response);
        let is_overview = url.ends_with("/models/overview.md") || url.ends_with("/models/overview");
        if url.contains("deprecations") {
            let changelog_out = crate::adapters::feeds::extract_changelog_entries(
                response,
                &crate::adapters::feeds::ChangelogExtractConfig {
                    model_id_prefixes: vec!["claude-".to_string()],
                    extract_heuristic_ids: false,
                    ..Default::default()
                },
            )?;
            merge_bundles(
                &mut observations,
                changelog_out.observations,
                "Anthropic deprecations extraction",
            );
        } else if observations.is_empty() {
            for id in extract_markdown_code_model_ids(response.body, &["claude-"]) {
                if !observations.iter().any(|b| b.model_id == id) {
                    let mut bundle = new_bundle(response, id);
                    finalize_bundle_unsupported(&mut bundle, "Anthropic markdown extraction");
                    observations.push(bundle);
                }
            }
        }

        let follow_urls = if is_overview {
            extract_llms_txt_links(
                response.body,
                url,
                &response.source.allowed_hosts,
                &["/docs/en/models/"],
                16,
            )
            .into_iter()
            .filter(|link| !link.ends_with("/overview") && !link.ends_with("/overview.md"))
            .map(|link| {
                if link.ends_with(".md") {
                    link
                } else {
                    format!("{link}.md")
                }
            })
            .collect()
        } else {
            Vec::new()
        };

        let coverage_claim = if observations.is_empty() {
            SourceCoverageClaim::PartialOrSubset
        } else {
            SourceCoverageClaim::EnumeratedListedModelsOnly
        };

        let mut output = SourceExtractionOutput::new(coverage_claim);
        output.follow_urls = follow_urls;
        if observations.is_empty() {
            output
                .warnings
                .push("no models extracted from Anthropic model documentation".to_string());
        }
        output.unsupported_fields =
            compute_output_unsupported_fields(response.source, &observations);
        output.observations = observations;
        Ok(output)
    }
}

/// Structured documentation proof adapter for Google Gemini's official model index and detail cards.
pub struct GoogleGeminiDocsAdapter;

impl GoogleGeminiDocsAdapter {
    pub const START_URL: &'static str = "https://aistudio.google.com/docs/models.md";

    pub fn source_descriptor() -> SourceDescriptor {
        SourceDescriptor {
            source_id: "google_gemini_docs_models".to_string(),
            provider_id: "google".to_string(),
            url: Self::START_URL.to_string(),
            kind: SourceKind::StructuredDocs,
            declared_capabilities: vec![
                FieldCapability::ModelId,
                FieldCapability::DisplayName,
                FieldCapability::ContextWindow,
                FieldCapability::MaxOutputTokens,
                FieldCapability::Modalities,
            ],
            authority: SourceAuthority::FirstPartyCreator,
            parser_id: "structured_docs_google_gemini".to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec![
                "aistudio.google.com".to_string(),
                "ai.google.dev".to_string(),
            ],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
            follow_policy: FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: vec![
                    "/docs/models/".to_string(),
                    "/gemini-api/docs/models/".to_string(),
                ],
                max_depth: 1,
                max_follow_urls: 30,
            },
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        }
    }
}

impl ProviderSourceAdapter for GoogleGeminiDocsAdapter {
    fn adapter_id(&self) -> &str {
        "google_gemini_docs"
    }

    fn provider_id(&self) -> &str {
        "google"
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        vec![Self::source_descriptor()]
    }

    async fn extract(
        &self,
        response: &SourceResponse<'_>,
    ) -> anyhow::Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "Google Gemini docs response returned non-success HTTP status {}",
                    response.status_code
                )),
            );
        }

        let url = effective_source_url(response);
        let path = url_path(url).unwrap_or_default();
        let is_detail = (path.starts_with("/docs/models/")
            && path.trim_end_matches('/') != "/docs/models"
            && path != "/docs/models.md")
            || (path.starts_with("/gemini-api/docs/models/")
                && path.trim_end_matches('/') != "/gemini-api/docs/models");

        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);

        if is_detail {
            let slug_hint = last_path_segment(&path)
                .map(|s| s.trim_end_matches(".md").to_string())
                .filter(|s| s != "models");
            let mut observations = extract_definition_list_metadata(response, slug_hint.as_deref());
            let md_table =
                extract_markdown_table_models(response, &FeatureMatrixOptions::default());
            merge_bundles(
                &mut observations,
                md_table,
                "Google Gemini detail card extraction",
            );
            let matrix = extract_html_feature_matrix(response, &FeatureMatrixOptions::default());
            merge_bundles(
                &mut observations,
                matrix,
                "Google Gemini detail card extraction",
            );
            let json_ld = extract_json_ld_models(response, DEFAULT_MAX_JSON_LD_BLOCKS);
            merge_bundles(
                &mut observations,
                json_ld,
                "Google Gemini detail card extraction",
            );

            if observations.is_empty() {
                output.warnings.push(format!(
                    "no structured detail-card specs extracted from Google Gemini page '{url}'"
                ));
            }
            output.unsupported_fields =
                compute_output_unsupported_fields(response.source, &observations);
            output.observations = observations;
        } else {
            let mut observations = extract_google_models_markdown(response);
            let html_matrix =
                extract_html_feature_matrix(response, &FeatureMatrixOptions::default());
            merge_bundles(
                &mut observations,
                html_matrix,
                "Google Gemini index page extraction",
            );
            let json_ld = extract_json_ld_models(response, DEFAULT_MAX_JSON_LD_BLOCKS);
            merge_bundles(
                &mut observations,
                json_ld,
                "Google Gemini index page extraction",
            );
            if observations.is_empty() {
                output.follow_urls = extract_bounded_follow_links(
                    response.body,
                    url,
                    &response.source.follow_policy,
                    &response.source.allowed_hosts,
                );
            }
            output.unsupported_fields =
                compute_output_unsupported_fields(response.source, &observations);
            output.observations = observations;
        }

        Ok(output)
    }
}

fn is_markdown_horizontal_rule(line: &str) -> bool {
    let mut chars = line.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '-' | '*' | '_') {
        return false;
    }
    let mut count = 1usize;
    for ch in chars {
        if ch != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

fn extract_google_models_markdown(response: &SourceResponse<'_>) -> Vec<ModelObservationBundle> {
    let mut out = extract_markdown_table_models(response, &FeatureMatrixOptions::default());
    let conf = confidence_for_authority(response.source.authority);
    let mut current: Option<ModelObservationBundle> = None;

    for raw_line in response.body.lines() {
        let line = raw_line.trim();
        if line.starts_with('#') || is_markdown_horizontal_rule(line) {
            if let Some(mut finished) = current.take() {
                finalize_bundle_unsupported(&mut finished, "Google AI Studio markdown extraction");
                merge_bundles(
                    &mut out,
                    vec![finished],
                    "Google AI Studio markdown extraction",
                );
            }
            continue;
        }
        if let Some(idx) = line.find("*Model code*") {
            if let Some(mut finished) = current.take() {
                finalize_bundle_unsupported(&mut finished, "Google AI Studio markdown extraction");
                merge_bundles(
                    &mut out,
                    vec![finished],
                    "Google AI Studio markdown extraction",
                );
            }
            let after = &line[idx + "*Model code*".len()..];
            let id = after
                .replace("**", "")
                .replace('`', "")
                .split_whitespace()
                .next()
                .map(|s| {
                    s.trim_matches(|c: char| {
                        !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.' | '_')
                    })
                    .to_ascii_lowercase()
                });
            if let Some(id) = id.filter(|s| looks_like_model_id(s) && is_google_first_party_id(s)) {
                current = Some(new_bundle(response, id));
            }
        } else if let Some(bundle) = current.as_mut() {
            if line.contains("*Context*")
                && let Some(tokens) = parse_token_count(&line.replace("**", ""))
                && bundle.context_window.is_none()
            {
                bundle.context_window = Some(make_observed_field(
                    response,
                    FieldState::Known(tokens),
                    Some(line),
                    conf,
                    None,
                ));
            } else if line.contains("*Max output*")
                && let Some(tokens) = parse_token_count(&line.replace("**", ""))
                && bundle.max_output_tokens.is_none()
            {
                bundle.max_output_tokens = Some(make_observed_field(
                    response,
                    FieldState::Known(tokens),
                    Some(line),
                    conf,
                    None,
                ));
            }
        }
    }
    if let Some(mut finished) = current.take() {
        finalize_bundle_unsupported(&mut finished, "Google AI Studio markdown extraction");
        merge_bundles(
            &mut out,
            vec![finished],
            "Google AI Studio markdown extraction",
        );
    }

    for id in extract_markdown_code_model_ids(
        response.body,
        &[
            "gemini-",
            "gemma-",
            "imagen-",
            "veo-",
            "lyria-",
            "text-embedding-",
            "embedding-",
        ],
    ) {
        if !out.iter().any(|b| b.model_id == id) {
            let mut bundle = new_bundle(response, id);
            finalize_bundle_unsupported(&mut bundle, "Google AI Studio markdown extraction");
            out.push(bundle);
        }
    }
    out
}

fn is_google_first_party_id(id: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "gemini-",
        "gemma-",
        "imagen-",
        "veo-",
        "lyria-",
        "chirp-",
        "learnlm-",
        "text-embedding-",
        "embedding-",
    ];
    PREFIXES.iter().any(|p| id.starts_with(p))
}

/// Structured documentation proof adapter for Mistral's official `llms.txt` index and model cards.
pub struct MistralDocsAdapter;

impl MistralDocsAdapter {
    pub const START_URL: &'static str = "https://docs.mistral.ai/llms.txt";

    pub fn source_descriptor() -> SourceDescriptor {
        SourceDescriptor {
            source_id: "mistral_docs_llms_index".to_string(),
            provider_id: "mistral".to_string(),
            url: Self::START_URL.to_string(),
            kind: SourceKind::StructuredDocs,
            declared_capabilities: vec![
                FieldCapability::ModelId,
                FieldCapability::DisplayName,
                FieldCapability::ContextWindow,
                FieldCapability::MaxOutputTokens,
            ],
            authority: SourceAuthority::FirstPartyCreator,
            parser_id: "structured_docs_mistral".to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec!["docs.mistral.ai".to_string()],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
            follow_policy: FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: vec!["/llms/models/".to_string(), "/model-cards/".to_string()],
                max_depth: 1,
                max_follow_urls: 35,
            },
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        }
    }
}

impl ProviderSourceAdapter for MistralDocsAdapter {
    fn adapter_id(&self) -> &str {
        "mistral_docs"
    }

    fn provider_id(&self) -> &str {
        "mistral"
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        vec![Self::source_descriptor()]
    }

    async fn extract(
        &self,
        response: &SourceResponse<'_>,
    ) -> anyhow::Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "Mistral docs response returned non-success HTTP status {}",
                    response.status_code
                )),
            );
        }

        let url = effective_source_url(response);
        let path = url_path(url).unwrap_or_default();
        let is_model_card = path.contains("/model-cards/") || path.contains("/llms/models/");

        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);

        if is_model_card {
            let mut warnings = Vec::new();
            let mut observations = if path.contains("/llms/models/") {
                extract_mistral_llms_card(response, &path, &mut warnings)
                    .into_iter()
                    .collect()
            } else {
                extract_mistral_model_card(response, &path, &mut warnings)
                    .into_iter()
                    .collect()
            };

            let json_ld = extract_json_ld_models(response, DEFAULT_MAX_JSON_LD_BLOCKS);
            merge_bundles(&mut observations, json_ld, "Mistral model-card extraction");

            output.warnings.extend(warnings);
            output.unsupported_fields =
                compute_output_unsupported_fields(response.source, &observations);
            output.observations = observations;
        } else if path.ends_with("/llms.txt") {
            let links = extract_llms_txt_links(
                response.body,
                url,
                &response.source.allowed_hosts,
                &["/llms/models/"],
                35,
            );
            output.follow_urls = links;
            let mut observations = Vec::new();
            for link in &output.follow_urls {
                if let Some(slug) = link
                    .trim_end_matches("/llms.txt")
                    .rsplit('/')
                    .next()
                    .filter(|s| is_canonical_mistral_id(s))
                {
                    let mut bundle = new_bundle(response, slug.to_string());
                    finalize_bundle_unsupported(&mut bundle, "Mistral llms.txt index");
                    observations.push(bundle);
                }
            }
            output.unsupported_fields =
                compute_output_unsupported_fields(response.source, &observations);
            output.observations = observations;
        } else {
            output.follow_urls = extract_bounded_follow_links(
                response.body,
                url,
                &response.source.follow_policy,
                &response.source.allowed_hosts,
            );

            let mut observations =
                extract_html_feature_matrix(response, &FeatureMatrixOptions::default());
            let json_ld = extract_json_ld_models(response, DEFAULT_MAX_JSON_LD_BLOCKS);
            merge_bundles(
                &mut observations,
                json_ld,
                "Mistral overview page extraction",
            );
            let next_data = extract_next_data_models(response, MAX_STRUCTURED_SCRIPT_BYTES);
            merge_bundles(
                &mut observations,
                next_data,
                "Mistral overview page extraction",
            );

            output.unsupported_fields =
                compute_output_unsupported_fields(response.source, &observations);
            output.observations = observations;
        }

        Ok(output)
    }
}

fn extract_mistral_llms_card(
    response: &SourceResponse<'_>,
    path: &str,
    _warnings: &mut Vec<String>,
) -> Option<ModelObservationBundle> {
    let mut ids = extract_markdown_code_model_ids(
        response.body,
        &[
            "mistral-",
            "codestral-",
            "mixtral-",
            "pixtral-",
            "devstral-",
            "voxtral-",
            "magistral-",
            "ministral-",
            "mathstral-",
            "leanstral-",
            "labs-",
            "open-mistral-",
            "open-mixtral-",
            "ocr-",
        ],
    );
    ids.retain(|id| is_canonical_mistral_id(id));

    let model_id = if let Some(first) = ids.into_iter().next() {
        first
    } else {
        let trimmed = path.trim_end_matches("/llms.txt");
        let slug = last_path_segment(trimmed)?;
        if !is_canonical_mistral_id(&slug) {
            return None;
        }
        slug
    };

    let mut bundle = new_bundle(response, model_id);
    let conf = confidence_for_authority(response.source.authority);
    if let Some(title) = response
        .body
        .lines()
        .find_map(|l| l.trim().strip_prefix("# "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        bundle.display_name = Some(make_observed_field(
            response,
            FieldState::Known(title.to_string()),
            Some(title),
            conf,
            None,
        ));
    }
    finalize_bundle_unsupported(&mut bundle, "Mistral llms.txt model card extraction");
    Some(bundle)
}

fn extract_mistral_model_card(
    response: &SourceResponse<'_>,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<ModelObservationBundle> {
    let doc = Html::parse_document(response.body);
    let btn_sel = Selector::parse("button").expect("valid static button selector");
    let code_sel = Selector::parse("code").expect("valid static code selector");

    let button_id = doc
        .select(&btn_sel)
        .map(|el| normalize_whitespace(&el.text().collect::<String>()))
        .find(|t| is_canonical_mistral_id(t));

    let (model_id, id_confidence) = if let Some(id) = button_id {
        (id, confidence_for_authority(response.source.authority))
    } else if let Some(code_id) = doc
        .select(&code_sel)
        .map(|el| normalize_whitespace(&el.text().collect::<String>()))
        .find(|t| is_canonical_mistral_id(t))
    {
        warnings.push(
            "canonical <button> model ID not found in Mistral model card; used <code> element match"
                .to_string(),
        );
        (
            code_id,
            inferred_confidence_for_authority(response.source.authority),
        )
    } else {
        let slug = last_path_segment(path).filter(|s| s != "model-cards")?;
        if !is_safe_explicit_id(&slug) {
            return None;
        }
        warnings.push(
            "canonical <button> model ID not found in Mistral model card; fell back to URL slug"
                .to_string(),
        );
        (
            slug,
            inferred_confidence_for_authority(response.source.authority),
        )
    };

    let mut bundles = extract_definition_list_metadata(response, Some(&model_id));
    let matrix = extract_html_feature_matrix(response, &FeatureMatrixOptions::default());
    merge_bundles(&mut bundles, matrix, "Mistral model-card extraction");

    if let Some(existing) = bundles.into_iter().find(|b| b.model_id == model_id) {
        return Some(existing);
    }

    let mut bundle = new_bundle(response, model_id);
    if let Some(h1) = extract_first_h1(&doc) {
        bundle.display_name = Some(make_observed_field(
            response,
            FieldState::Known(h1.clone()),
            Some(&h1),
            id_confidence,
            None,
        ));
    }
    finalize_bundle_unsupported(&mut bundle, "Mistral model-card extraction");
    Some(bundle)
}

/// Returns true if `s` looks like a compact canonical Mistral API model ID rather than
/// a dated verbose model-card URL slug (e.g. `mistral-medium-3-5` vs `mistral-medium-3-5-26-04`).
fn is_canonical_mistral_id(s: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "mistral-",
        "codestral-",
        "mixtral-",
        "pixtral-",
        "devstral-",
        "voxtral-",
        "magistral-",
        "ministral-",
        "mathstral-",
        "leanstral-",
        "labs-",
        "open-mistral-",
        "open-mixtral-",
        "ocr-",
    ];
    let hyphen_count = s.chars().filter(|&c| c == '-').count();
    !s.ends_with("-latest") && hyphen_count <= 5 && PREFIXES.iter().any(|p| s.starts_with(p))
}

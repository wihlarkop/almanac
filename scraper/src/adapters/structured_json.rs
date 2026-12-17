//! Reusable structured JSON list and OpenAPI 3.0/3.1 source adapters (BE-18 / issue #73).
//!
//! Converts official public JSON model-list responses and OpenAPI specifications
//! into typed `ModelObservationBundle` records with per-field provenance, bounded
//! raw excerpts, explicit unsupported-field tracking, and conservative coverage claims.

use crate::observation::{
    Confidence, CreatorAttribution, FieldState, ModelObservationBundle, ObservedDecisionApi,
    ObservedField, ObservedLifecycle, ObservedModalities, ObservedParameters,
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
use anyhow::{Context, Result};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub const STRUCTURED_JSON_PARSER_ID: &str = "structured_json_list";
pub const OPENAPI_PARSER_ID: &str = "openapi_json";
pub const PARSER_VERSION: &str = "0.1.0";

const DEFAULT_MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
const DEFAULT_MAX_ITEMS: usize = 2048;
const HARD_MAX_ITEMS: usize = 10_000;
const DEFAULT_MAX_FOLLOW_URLS: usize = 16;
const HARD_MAX_FOLLOW_URLS: usize = 64;
const DEFAULT_OPENAPI_MAX_DEPTH: usize = 24;
const HARD_OPENAPI_MAX_DEPTH: usize = 64;
const DEFAULT_OPENAPI_MAX_NODES: usize = 20_000;
const HARD_OPENAPI_MAX_NODES: usize = 100_000;
const DEFAULT_OPENAPI_MAX_MODELS: usize = 1024;
const MAX_SKIPPED_WARNINGS: usize = 10;

const TYPESAFE_PROVIDER_ID: &str = "typesafe";
const TYPESAFE_OPENAPI_JSON_URL: &str = "https://api.typesafe.ai/openapi.json";
const TYPESAFE_MODELS_MD_URL: &str = "https://docs.typesafe.ai/models.md";
const TYPESAFE_CHANGELOG_MD_URL: &str = "https://docs.typesafe.ai/changelog.md";
const TYPESAFE_BLOG_INTRO_URL: &str =
    "https://typesafe.ai/blog/introducing-system-one-models-and-jev";

/// Configuration for extracting model observations from a structured JSON list endpoint.
///
/// Field paths support direct object keys, dot-delimited nested paths (e.g.
/// `"pricing.prompt"`), and RFC 6901 JSON pointers (e.g. `"/pricing/input"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructuredJsonListConfig {
    /// Optional RFC 6901 JSON pointer to the array of model items.
    /// When `None`, auto-detects root array `[...]`, `"/data"`, or `"/models"`.
    pub items_pointer: Option<String>,
    pub id_field: String,
    pub display_name_field: Option<String>,
    pub context_window_field: Option<String>,
    pub max_output_tokens_field: Option<String>,
    pub family_field: Option<String>,
    pub aliases_field: Option<String>,
    pub replacement_field: Option<String>,
    pub lifecycle_field: Option<String>,
    pub release_date_field: Option<String>,
    pub deprecation_date_field: Option<String>,
    pub sunset_date_field: Option<String>,
    pub modalities_field: Option<String>,
    pub input_modalities_field: Option<String>,
    pub output_modalities_field: Option<String>,
    pub capabilities_field: Option<String>,
    pub parameters_field: Option<String>,
    pub endpoint_family_field: Option<String>,
    pub pricing_input_field: Option<String>,
    pub pricing_output_field: Option<String>,
    pub pricing_currency_field: Option<String>,
    pub pricing_unit_field: Option<String>,
    pub pricing_scale_denominator_field: Option<String>,
    pub default_pricing_currency: Option<String>,
    pub default_pricing_unit: Option<BillingUnitKind>,
    pub default_pricing_scale_denominator: Option<u64>,
    pub default_pricing_modality: Option<PricingModality>,
    pub seller_role: Option<SellerRole>,
    /// Optional RFC 6901 pointer to a pagination cursor string in the root object.
    pub next_cursor_pointer: Option<String>,
    /// Optional RFC 6901 pointer to a full/relative next-page URL in the root object.
    pub next_page_url_pointer: Option<String>,
    /// Query parameter name used when constructing a follow URL from `next_cursor_pointer`.
    pub cursor_query_param: Option<String>,
    /// Optional RFC 6901 pointer to a boolean `has_more` indicator in the root object.
    pub has_more_pointer: Option<String>,
    pub max_follow_urls: usize,
    pub max_items: usize,
    pub max_json_bytes: usize,
    pub confidence: Option<Confidence>,
    pub creator_attribution: Option<CreatorAttribution>,
    pub coverage_claim: Option<SourceCoverageClaim>,
}

impl Default for StructuredJsonListConfig {
    fn default() -> Self {
        Self {
            items_pointer: None,
            id_field: "id".to_string(),
            display_name_field: Some("display_name".to_string()),
            context_window_field: Some("context_window".to_string()),
            max_output_tokens_field: Some("max_output_tokens".to_string()),
            family_field: Some("family".to_string()),
            aliases_field: Some("aliases".to_string()),
            replacement_field: Some("replacement".to_string()),
            lifecycle_field: Some("status".to_string()),
            release_date_field: Some("release_date".to_string()),
            deprecation_date_field: Some("deprecation_date".to_string()),
            sunset_date_field: Some("sunset_date".to_string()),
            modalities_field: Some("modalities".to_string()),
            input_modalities_field: None,
            output_modalities_field: None,
            capabilities_field: Some("capabilities".to_string()),
            parameters_field: Some("parameters".to_string()),
            endpoint_family_field: Some("endpoint_family".to_string()),
            pricing_input_field: None,
            pricing_output_field: None,
            pricing_currency_field: None,
            pricing_unit_field: None,
            pricing_scale_denominator_field: None,
            default_pricing_currency: None,
            default_pricing_unit: None,
            default_pricing_scale_denominator: None,
            default_pricing_modality: None,
            seller_role: None,
            next_cursor_pointer: Some("/next_cursor".to_string()),
            next_page_url_pointer: Some("/next_page_url".to_string()),
            cursor_query_param: None,
            has_more_pointer: Some("/has_more".to_string()),
            max_follow_urls: DEFAULT_MAX_FOLLOW_URLS,
            max_items: DEFAULT_MAX_ITEMS,
            max_json_bytes: DEFAULT_MAX_JSON_BYTES,
            confidence: None,
            creator_attribution: None,
            coverage_claim: None,
        }
    }
}

impl StructuredJsonListConfig {
    /// Minimal configuration that only extracts `id` (and optional pagination links)
    /// without guessing optional field names.
    pub fn minimal(id_field: impl Into<String>) -> Self {
        Self {
            items_pointer: None,
            id_field: id_field.into(),
            display_name_field: None,
            context_window_field: None,
            max_output_tokens_field: None,
            family_field: None,
            aliases_field: None,
            replacement_field: None,
            lifecycle_field: None,
            release_date_field: None,
            deprecation_date_field: None,
            sunset_date_field: None,
            modalities_field: None,
            input_modalities_field: None,
            output_modalities_field: None,
            capabilities_field: None,
            parameters_field: None,
            endpoint_family_field: None,
            pricing_input_field: None,
            pricing_output_field: None,
            pricing_currency_field: None,
            pricing_unit_field: None,
            pricing_scale_denominator_field: None,
            default_pricing_currency: None,
            default_pricing_unit: None,
            default_pricing_scale_denominator: None,
            default_pricing_modality: None,
            seller_role: None,
            next_cursor_pointer: None,
            next_page_url_pointer: None,
            cursor_query_param: None,
            has_more_pointer: None,
            max_follow_urls: DEFAULT_MAX_FOLLOW_URLS,
            max_items: DEFAULT_MAX_ITEMS,
            max_json_bytes: DEFAULT_MAX_JSON_BYTES,
            confidence: None,
            creator_attribution: None,
            coverage_claim: None,
        }
    }

    fn configured_capabilities(&self) -> BTreeSet<FieldCapability> {
        let mut caps = BTreeSet::new();
        caps.insert(FieldCapability::ModelId);
        if self.display_name_field.is_some() {
            caps.insert(FieldCapability::DisplayName);
        }
        if self.family_field.is_some() {
            caps.insert(FieldCapability::ModelFamily);
        }
        if self.aliases_field.is_some() {
            caps.insert(FieldCapability::Alias);
        }
        if self.replacement_field.is_some() {
            caps.insert(FieldCapability::Replacement);
        }
        if self.context_window_field.is_some() {
            caps.insert(FieldCapability::ContextWindow);
        }
        if self.max_output_tokens_field.is_some() {
            caps.insert(FieldCapability::MaxOutputTokens);
        }
        if self.lifecycle_field.is_some() {
            caps.insert(FieldCapability::LifecycleStatus);
        }
        if self.release_date_field.is_some() {
            caps.insert(FieldCapability::ReleaseDate);
        }
        if self.deprecation_date_field.is_some() {
            caps.insert(FieldCapability::DeprecationDate);
        }
        if self.sunset_date_field.is_some() {
            caps.insert(FieldCapability::SunsetDate);
        }
        if self.modalities_field.is_some()
            || self.input_modalities_field.is_some()
            || self.output_modalities_field.is_some()
        {
            caps.insert(FieldCapability::Modalities);
        }
        if self.capabilities_field.is_some() {
            caps.insert(FieldCapability::Capabilities);
        }
        if self.parameters_field.is_some() {
            caps.insert(FieldCapability::Parameters);
        }
        if self.endpoint_family_field.is_some() {
            caps.insert(FieldCapability::EndpointFamily);
        }
        if self.pricing_input_field.is_some() || self.pricing_output_field.is_some() {
            caps.insert(FieldCapability::Pricing);
        }
        caps
    }
}

/// Configuration for extracting model observations from OpenAPI 3.0/3.1 JSON specs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenApiExtractConfig {
    pub max_json_bytes: usize,
    pub max_depth: usize,
    pub max_nodes_visited: usize,
    pub max_models: usize,
    /// Optional schema names under `components.schemas` to prioritize/filter.
    /// When empty, all schemas under `components.schemas` are inspected within bounds.
    pub schema_names: Vec<String>,
    /// Property names whose enum/const/variant values denote model IDs.
    pub model_property_names: Vec<String>,
    pub include_schema_x_model_id: bool,
    pub include_enum_model_ids: bool,
    pub include_default_model_id: bool,
    pub extract_endpoint_families: bool,
    pub confidence: Option<Confidence>,
    pub creator_attribution: Option<CreatorAttribution>,
    pub coverage_claim: Option<SourceCoverageClaim>,
}

impl Default for OpenApiExtractConfig {
    fn default() -> Self {
        Self {
            max_json_bytes: DEFAULT_MAX_JSON_BYTES,
            max_depth: DEFAULT_OPENAPI_MAX_DEPTH,
            max_nodes_visited: DEFAULT_OPENAPI_MAX_NODES,
            max_models: DEFAULT_OPENAPI_MAX_MODELS,
            schema_names: Vec::new(),
            model_property_names: vec![
                "model".to_string(),
                "model_id".to_string(),
                "modelId".to_string(),
                "id".to_string(),
            ],
            include_schema_x_model_id: true,
            include_enum_model_ids: true,
            include_default_model_id: false,
            extract_endpoint_families: true,
            confidence: None,
            creator_attribution: None,
            coverage_claim: None,
        }
    }
}

/// Extract typed model observations and bounded pagination follow URLs from a
/// structured JSON model-list response.
pub fn extract_model_list_json(
    response: &SourceResponse<'_>,
    config: &StructuredJsonListConfig,
) -> Result<SourceExtractionOutput> {
    if !response.is_extractable() {
        return Ok(
            SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                "non-success HTTP status {} for {}; skipping structured JSON extraction",
                response.status_code,
                effective_source_url(response)
            )),
        );
    }

    let max_bytes = bounded_limit(
        config.max_json_bytes,
        DEFAULT_MAX_JSON_BYTES,
        DEFAULT_MAX_JSON_BYTES * 4,
    );
    anyhow::ensure!(
        response.body.len() <= max_bytes,
        "JSON response body ({} bytes) exceeds max_json_bytes ({max_bytes})",
        response.body.len()
    );

    let root: Value = serde_json::from_str(response.body).with_context(|| {
        format!(
            "parsing JSON response from {}",
            effective_source_url(response)
        )
    })?;

    let items = resolve_model_list_array(&root, config.items_pointer.as_deref())?;
    let max_items = bounded_limit(config.max_items, DEFAULT_MAX_ITEMS, HARD_MAX_ITEMS);
    let truncated_items = items.len() > max_items;

    let ctx = ExtractionContext::new(
        response,
        config.confidence,
        config.creator_attribution.as_ref(),
    );
    let configured_caps = config.configured_capabilities();

    let mut observations = Vec::with_capacity(items.len().min(max_items));
    let mut warnings = Vec::new();
    let mut skipped_missing_id = 0usize;

    for (idx, item) in items.iter().take(max_items).enumerate() {
        match extract_single_list_item(item, config, &ctx) {
            Some(bundle) => observations.push(bundle),
            None => {
                skipped_missing_id += 1;
                if warnings.len() < MAX_SKIPPED_WARNINGS {
                    warnings.push(format!(
                        "skipped item[{idx}] because '{}' did not yield a non-empty string model_id",
                        config.id_field
                    ));
                }
            }
        }
    }

    if truncated_items {
        warnings.push(format!(
            "model list truncated from {} items to max_items={max_items}",
            items.len()
        ));
    }
    if skipped_missing_id > MAX_SKIPPED_WARNINGS {
        warnings.push(format!(
            "additional {} items skipped due to missing or non-string '{}'",
            skipped_missing_id - MAX_SKIPPED_WARNINGS,
            config.id_field
        ));
    }

    let pagination = extract_pagination_follow_urls(&root, response, config, &mut warnings);

    let base_claim = config.coverage_claim.unwrap_or_else(|| {
        if truncated_items
            || pagination.has_more_pages
            || !pagination.follow_urls.is_empty()
            || response.source.coverage_expectation == SourceCoverageExpectation::PartialModelSubset
        {
            SourceCoverageClaim::PartialOrSubset
        } else {
            SourceCoverageClaim::EnumeratedListedModelsOnly
        }
    });

    let coverage_claim =
        if pagination.has_more_pages || !pagination.follow_urls.is_empty() || truncated_items {
            SourceCoverageClaim::PartialOrSubset
        } else {
            base_claim
        };

    let mut output = SourceExtractionOutput::new(coverage_claim);
    output.observations = observations;
    output.follow_urls = pagination.follow_urls;
    output.warnings = warnings;
    output.unsupported_fields =
        undeclared_source_capabilities(&response.source.declared_capabilities, &configured_caps);
    Ok(output)
}

/// Extract typed model observations from an OpenAPI 3.0/3.1 JSON specification
/// with strict depth, node-visit, and model-count bounds.
pub fn extract_openapi_models(
    response: &SourceResponse<'_>,
    config: &OpenApiExtractConfig,
) -> Result<SourceExtractionOutput> {
    if !response.is_extractable() {
        return Ok(
            SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                "non-success HTTP status {} for {}; skipping OpenAPI extraction",
                response.status_code,
                effective_source_url(response)
            )),
        );
    }

    let max_bytes = bounded_limit(
        config.max_json_bytes,
        DEFAULT_MAX_JSON_BYTES,
        DEFAULT_MAX_JSON_BYTES * 4,
    );
    anyhow::ensure!(
        response.body.len() <= max_bytes,
        "OpenAPI JSON body ({} bytes) exceeds max_json_bytes ({max_bytes})",
        response.body.len()
    );

    let root: Value = serde_json::from_str(response.body).with_context(|| {
        format!(
            "parsing OpenAPI JSON from {}",
            effective_source_url(response)
        )
    })?;

    let Some(root_obj) = root.as_object() else {
        anyhow::bail!("OpenAPI specification root must be a JSON object");
    };

    let openapi_version = root_obj.get("openapi").and_then(Value::as_str);
    match openapi_version {
        Some(ver) if ver.starts_with("3.") => {}
        Some(ver) => {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "unsupported OpenAPI version '{ver}'; only OpenAPI 3.0/3.1 JSON is supported"
                )),
            );
        }
        None => {
            let looks_like_openapi =
                root_obj.contains_key("paths") || root_obj.contains_key("components");
            if !looks_like_openapi {
                anyhow::bail!(
                    "JSON document does not declare an 'openapi' 3.x version or paths/components"
                );
            }
        }
    }

    let mut budget = WalkBudget {
        max_depth: bounded_limit(
            config.max_depth,
            DEFAULT_OPENAPI_MAX_DEPTH,
            HARD_OPENAPI_MAX_DEPTH,
        ),
        max_nodes: bounded_limit(
            config.max_nodes_visited,
            DEFAULT_OPENAPI_MAX_NODES,
            HARD_OPENAPI_MAX_NODES,
        ),
        nodes_visited: 0,
        max_models: bounded_limit(
            config.max_models,
            DEFAULT_OPENAPI_MAX_MODELS,
            HARD_MAX_ITEMS,
        ),
        depth_truncated: false,
        node_truncated: false,
        model_truncated: false,
    };

    let ctx = ExtractionContext::new(
        response,
        config.confidence,
        config.creator_attribution.as_ref(),
    );
    let mut models: BTreeMap<String, ModelObservationBundle> = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut visited_refs = Vec::new();

    if let Some(schemas) = root_obj
        .get("components")
        .and_then(Value::as_object)
        .and_then(|c| c.get("schemas"))
        .and_then(Value::as_object)
    {
        for (schema_name, schema_val) in schemas {
            if !config.schema_names.is_empty()
                && !config.schema_names.iter().any(|s| s == schema_name)
            {
                continue;
            }
            if budget.should_stop() {
                break;
            }
            let location = format!("components.schemas.{schema_name}");
            let is_model_named_schema = schema_name_looks_like_model(schema_name)
                || config.schema_names.iter().any(|s| s == schema_name);
            extract_openapi_schema_node(
                &root,
                schema_val,
                &location,
                None,
                is_model_named_schema,
                0,
                &mut visited_refs,
                &mut budget,
                config,
                &ctx,
                &mut models,
                &mut warnings,
            );
        }
    }

    if let Some(paths) = root_obj.get("paths").and_then(Value::as_object) {
        for (path_str, path_item) in paths {
            if budget.should_stop() {
                break;
            }
            extract_openapi_path_item(
                &root,
                path_str,
                path_item,
                &mut visited_refs,
                &mut budget,
                config,
                &ctx,
                &mut models,
                &mut warnings,
            );
        }
    }

    if budget.depth_truncated {
        warnings.push(format!(
            "OpenAPI traversal reached max_depth={}; deeper nested schemas were not inspected",
            budget.max_depth
        ));
    }
    if budget.node_truncated {
        warnings.push(format!(
            "OpenAPI traversal reached max_nodes_visited={}",
            budget.max_nodes
        ));
    }
    if budget.model_truncated {
        warnings.push(format!(
            "OpenAPI extraction reached max_models={}; remaining entries truncated",
            budget.max_models
        ));
    }

    if models.is_empty() {
        warnings.push(
            "OpenAPI spec contained no explicit model_id enum, const, or x-model-id declarations"
                .to_string(),
        );
    }

    let mut observations: Vec<ModelObservationBundle> = models.into_values().collect();
    for bundle in &mut observations {
        finalize_unsupported_fields(bundle);
    }

    let truncated = budget.depth_truncated || budget.node_truncated || budget.model_truncated;
    let coverage_claim = if truncated
        || response.source.coverage_expectation == SourceCoverageExpectation::PartialModelSubset
    {
        SourceCoverageClaim::PartialOrSubset
    } else {
        config
            .coverage_claim
            .unwrap_or(SourceCoverageClaim::EnumeratedListedModelsOnly)
    };

    let mut supported_caps = BTreeSet::from([
        FieldCapability::ModelId,
        FieldCapability::DisplayName,
        FieldCapability::ModelFamily,
        FieldCapability::Alias,
        FieldCapability::ContextWindow,
        FieldCapability::MaxOutputTokens,
        FieldCapability::LifecycleStatus,
        FieldCapability::Modalities,
    ]);
    if config.extract_endpoint_families {
        supported_caps.insert(FieldCapability::EndpointFamily);
    }

    let mut output = SourceExtractionOutput::new(coverage_claim);
    output.observations = observations;
    output.warnings = warnings;
    output.unsupported_fields =
        undeclared_source_capabilities(&response.source.declared_capabilities, &supported_caps);
    Ok(output)
}

/// Generic configurable `ProviderSourceAdapter` for any provider's documented
/// public JSON model-list or OpenAPI 3.0/3.1 source.
#[derive(Debug, Clone)]
pub enum PublicJsonExtractMode {
    ModelList(Box<StructuredJsonListConfig>),
    OpenApi(OpenApiExtractConfig),
}

#[derive(Debug, Clone)]
pub struct PublicJsonSourceEntry {
    pub descriptor: SourceDescriptor,
    pub mode: PublicJsonExtractMode,
}

#[derive(Debug, Clone)]
pub struct PublicModelJsonAdapter {
    adapter_id: String,
    provider_id: String,
    entries: Vec<PublicJsonSourceEntry>,
}

impl PublicModelJsonAdapter {
    pub fn new(
        adapter_id: impl Into<String>,
        provider_id: impl Into<String>,
        entries: Vec<PublicJsonSourceEntry>,
    ) -> Self {
        Self {
            adapter_id: adapter_id.into(),
            provider_id: provider_id.into(),
            entries,
        }
    }

    pub fn for_model_list(
        adapter_id: impl Into<String>,
        descriptor: SourceDescriptor,
        config: StructuredJsonListConfig,
    ) -> Self {
        let provider_id = descriptor.provider_id.clone();
        Self {
            adapter_id: adapter_id.into(),
            provider_id,
            entries: vec![PublicJsonSourceEntry {
                descriptor,
                mode: PublicJsonExtractMode::ModelList(Box::new(config)),
            }],
        }
    }

    pub fn for_openapi(
        adapter_id: impl Into<String>,
        descriptor: SourceDescriptor,
        config: OpenApiExtractConfig,
    ) -> Self {
        let provider_id = descriptor.provider_id.clone();
        Self {
            adapter_id: adapter_id.into(),
            provider_id,
            entries: vec![PublicJsonSourceEntry {
                descriptor,
                mode: PublicJsonExtractMode::OpenApi(config),
            }],
        }
    }

    pub fn with_source(
        mut self,
        descriptor: SourceDescriptor,
        mode: PublicJsonExtractMode,
    ) -> Self {
        self.entries
            .push(PublicJsonSourceEntry { descriptor, mode });
        self
    }
}

impl ProviderSourceAdapter for PublicModelJsonAdapter {
    fn adapter_id(&self) -> &str {
        &self.adapter_id
    }

    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        self.entries.iter().map(|e| e.descriptor.clone()).collect()
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        let matched = self
            .entries
            .iter()
            .find(|e| e.descriptor.source_id == response.source.source_id)
            .or_else(|| {
                let by_kind: Vec<&PublicJsonSourceEntry> = self
                    .entries
                    .iter()
                    .filter(|e| e.descriptor.kind == response.source.kind)
                    .collect();
                if by_kind.len() == 1 {
                    Some(by_kind[0])
                } else {
                    None
                }
            });

        match matched.map(|entry| &entry.mode) {
            Some(PublicJsonExtractMode::ModelList(config)) => {
                extract_model_list_json(response, config)
            }
            Some(PublicJsonExtractMode::OpenApi(config)) => {
                extract_openapi_models(response, config)
            }
            None => match response.source.kind {
                SourceKind::PublicModelListApi => {
                    extract_model_list_json(response, &StructuredJsonListConfig::default())
                }
                SourceKind::OfficialOpenApiJson => {
                    extract_openapi_models(response, &OpenApiExtractConfig::default())
                }
                other => Ok(SourceExtractionOutput::new(SourceCoverageClaim::Unverified)
                    .with_warning(format!(
                        "source_id '{}' with kind '{other}' is not a structured JSON/OpenAPI source",
                        response.source.source_id
                    ))),
            },
        }
    }
}

/// Functional proof adapter for TypeSafe AI (`provider_id: "typesafe"`),
/// strictly grounded in the documented URLs and creator policy in `docs/ROADMAP.md`
/// (BE-17 #72 / BE-18 #73).
///
/// Never fabricates model IDs, chat-completion assumptions, or live verification:
/// non-API or HTML responses emit explicit `LIVE_SOURCE_UNVERIFIED` warnings and
/// `SourceCoverageClaim::Unverified`.
#[derive(Debug, Clone)]
pub struct TypeSafePublicApiAdapter {
    models_list_source: Option<SourceDescriptor>,
}

impl TypeSafePublicApiAdapter {
    pub fn new() -> Self {
        Self {
            models_list_source: None,
        }
    }

    /// Optionally register an explicit `PublicModelListApi` source URL (e.g. a
    /// verified `/v1/models` endpoint) without hardcoding unverified API URLs.
    pub fn with_models_list_source(
        mut self,
        url: impl Into<String>,
        request_headers: Vec<(String, String)>,
    ) -> Self {
        let url_str = url.into();
        let allowed_hosts = Url::parse(&url_str)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .into_iter()
            .collect();
        self.models_list_source = Some(SourceDescriptor {
            source_id: "typesafe_public_models_api".to_string(),
            provider_id: TYPESAFE_PROVIDER_ID.to_string(),
            url: url_str,
            kind: SourceKind::PublicModelListApi,
            declared_capabilities: vec![
                FieldCapability::ModelId,
                FieldCapability::DisplayName,
                FieldCapability::ModelFamily,
                FieldCapability::Alias,
                FieldCapability::LifecycleStatus,
                FieldCapability::EndpointFamily,
                FieldCapability::SupportedEndpointFamilies,
                FieldCapability::DecisionApi,
            ],
            authority: SourceAuthority::FirstPartyCreator,
            parser_id: STRUCTURED_JSON_PARSER_ID.to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts,
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
            follow_policy: FollowLinkPolicy::PaginationNextLink { max_pages: 8 },
            disposition: SourceDisposition::Active,
            request_headers,
        });
        self
    }

    fn creator_attribution() -> CreatorAttribution {
        CreatorAttribution {
            claimed_creator: TYPESAFE_PROVIDER_ID.to_string(),
            authority: SourceAuthority::FirstPartyCreator,
            evidence_url: TYPESAFE_BLOG_INTRO_URL.to_string(),
            note: Some(
                "TypeSafe AI is the first-party creator of the Jev System One model family (ROADMAP BE-17 #72); OpenAPI JSON is https://api.typesafe.ai/openapi.json (GET /v1/models requires bearer auth); LIVE_SOURCE_UNVERIFIED until live inspection."
                    .to_string(),
            ),
        }
    }

    fn model_list_config() -> StructuredJsonListConfig {
        StructuredJsonListConfig {
            creator_attribution: Some(Self::creator_attribution()),
            coverage_claim: Some(SourceCoverageClaim::PartialOrSubset),
            ..Default::default()
        }
    }

    fn openapi_config() -> OpenApiExtractConfig {
        OpenApiExtractConfig {
            creator_attribution: Some(Self::creator_attribution()),
            coverage_claim: Some(SourceCoverageClaim::PartialOrSubset),
            ..Default::default()
        }
    }
}

impl Default for TypeSafePublicApiAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl ProviderSourceAdapter for TypeSafePublicApiAdapter {
    fn adapter_id(&self) -> &str {
        "typesafe_public_api"
    }

    fn provider_id(&self) -> &str {
        TYPESAFE_PROVIDER_ID
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        let mut sources = vec![
            SourceDescriptor {
                source_id: "typesafe_models_md".to_string(),
                provider_id: TYPESAFE_PROVIDER_ID.to_string(),
                url: TYPESAFE_MODELS_MD_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![
                    FieldCapability::ModelId,
                    FieldCapability::DisplayName,
                    FieldCapability::ModelFamily,
                    FieldCapability::ContextWindow,
                    FieldCapability::LifecycleStatus,
                    FieldCapability::Modalities,
                    FieldCapability::EndpointFamily,
                    FieldCapability::DecisionApi,
                    FieldCapability::Pricing,
                ],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: "typesafe_docs_markdown".to_string(),
                parser_version: PARSER_VERSION.to_string(),
                allowed_hosts: vec!["docs.typesafe.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::AuthoritativeModelIndex,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "typesafe_changelog_md".to_string(),
                provider_id: TYPESAFE_PROVIDER_ID.to_string(),
                url: TYPESAFE_CHANGELOG_MD_URL.to_string(),
                kind: SourceKind::OfficialChangelog,
                declared_capabilities: vec![
                    FieldCapability::ModelId,
                    FieldCapability::ReleaseDate,
                    FieldCapability::LifecycleStatus,
                ],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: "typesafe_docs_markdown".to_string(),
                parser_version: PARSER_VERSION.to_string(),
                allowed_hosts: vec!["docs.typesafe.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::LifecycleChangelog,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "typesafe_openapi_json".to_string(),
                provider_id: TYPESAFE_PROVIDER_ID.to_string(),
                url: TYPESAFE_OPENAPI_JSON_URL.to_string(),
                kind: SourceKind::OfficialOpenApiJson,
                declared_capabilities: vec![
                    FieldCapability::ModelId,
                    FieldCapability::DisplayName,
                    FieldCapability::EndpointFamily,
                    FieldCapability::LifecycleStatus,
                    FieldCapability::DecisionApi,
                ],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: OPENAPI_PARSER_ID.to_string(),
                parser_version: PARSER_VERSION.to_string(),
                allowed_hosts: vec!["api.typesafe.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
        ];

        if let Some(models_src) = &self.models_list_source {
            sources.push(models_src.clone());
        }

        sources
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "LIVE_SOURCE_UNVERIFIED: non-success HTTP status {} from {}",
                    response.status_code,
                    effective_source_url(response)
                )),
            );
        }

        match response.source.kind {
            SourceKind::PublicModelListApi => {
                if looks_non_json_payload(response) {
                    return Ok(SourceExtractionOutput::new(SourceCoverageClaim::Unverified)
                        .with_warning(format!(
                            "LIVE_SOURCE_UNVERIFIED: {} returned non-JSON content for PublicModelListApi",
                            effective_source_url(response)
                        )));
                }
                extract_model_list_json(response, &Self::model_list_config())
            }
            SourceKind::OfficialOpenApiJson => {
                if looks_non_json_payload(response) {
                    return Ok(SourceExtractionOutput::new(SourceCoverageClaim::Unverified)
                        .with_warning(format!(
                            "LIVE_SOURCE_UNVERIFIED: {} returned non-JSON/HTML content; structured OpenAPI JSON endpoint not verified",
                            effective_source_url(response)
                        )));
                }
                let mut output = extract_openapi_models(response, &Self::openapi_config())?;
                // OpenAPI 3.1.0 describes /v1/systemone and aliases; enumerate any jev-*
                // versioned IDs or aliases only if explicitly present in the spec.
                if output.observations.is_empty() {
                    output.coverage_claim = SourceCoverageClaim::PartialOrSubset;
                    output.warnings.push(format!(
                        "{} describes /v1/systemone OpenAPI contract (GET /v1/models requires bearer auth); concrete model IDs come from docs.typesafe.ai/models.md",
                        effective_source_url(response)
                    ));
                }
                Ok(output)
            }
            SourceKind::StructuredDocs => Ok(extract_typesafe_markdown_models(response)),
            SourceKind::OfficialChangelog => Ok(extract_typesafe_changelog_entries(response)),
            other => Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "LIVE_SOURCE_UNVERIFIED: non-API source kind '{other}' ({}) is not extractable",
                    effective_source_url(response)
                )),
            ),
        }
    }
}

fn extract_typesafe_changelog_entries(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let ctx = ExtractionContext::new(response, Some(Confidence::Official), None);
    let sections = split_typesafe_changelog_sections(response.body);
    let mut observations = Vec::new();
    let mut seen_ids = HashSet::new();

    for section in sections {
        let Some(model_id) = extract_typesafe_changelog_model_id(&section.lines) else {
            continue;
        };
        if !seen_ids.insert(model_id.clone()) {
            continue;
        }

        let mut bundle = ctx.empty_bundle(model_id.clone());
        bundle.creator_attribution = Some(ctx.field(
            FieldState::Known(TypeSafePublicApiAdapter::creator_attribution()),
            Some("TypeSafe AI first-party changelog"),
            None,
        ));

        for line in &section.lines {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with('-') {
                continue;
            }
            if let Some(date) = parse_english_or_iso_date(trimmed) {
                bundle.release_date = Some(ctx.field(FieldState::Known(date), Some(trimmed), None));
                break;
            }
        }
        if bundle.release_date.is_none() {
            for line in &section.lines {
                if let Some(date) = parse_english_or_iso_date(line) {
                    bundle.release_date =
                        Some(ctx.field(FieldState::Known(date), Some(line.trim()), None));
                    break;
                }
            }
        }

        // Only record an explicit deprecation/retirement notice specifically targeting
        // this entry's model ID; never promote a changelog mention to Active.
        if let Some((status, excerpt, dep_date, sun_date)) =
            detect_typesafe_entry_deprecation(&section, &model_id, response.retrieved_at)
        {
            bundle.lifecycle_status =
                Some(ctx.field(FieldState::Known(status), Some(&excerpt), None));
            if let Some(d) = dep_date {
                bundle.deprecation_date =
                    Some(ctx.field(FieldState::Known(d), Some(&excerpt), None));
            }
            if let Some(d) = sun_date {
                bundle.sunset_date = Some(ctx.field(FieldState::Known(d), Some(&excerpt), None));
            }
        }

        finalize_unsupported_fields(&mut bundle);
        observations.push(bundle);
    }

    let claim = if observations.is_empty() {
        SourceCoverageClaim::CandidateDiscoveryOnly
    } else {
        SourceCoverageClaim::PartialOrSubset
    };
    let mut output = SourceExtractionOutput::new(claim);
    output.observations = observations;
    output
}

struct TypeSafeChangelogSection {
    heading: String,
    lines: Vec<String>,
}

fn split_typesafe_changelog_sections(body: &str) -> Vec<TypeSafeChangelogSection> {
    let mut sections = Vec::new();
    let mut current: Option<TypeSafeChangelogSection> = None;
    let mut in_fence = false;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence && is_typesafe_changelog_heading(trimmed) {
            if let Some(done) = current.take() {
                sections.push(done);
            }
            let heading = trimmed
                .trim_start_matches('#')
                .trim()
                .trim_matches('*')
                .trim()
                .to_string();
            current = Some(TypeSafeChangelogSection {
                heading,
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(sec) = current.as_mut()
            && !in_fence
            && !trimmed.is_empty()
        {
            sec.lines.push(trimmed.to_string());
        }
    }

    if let Some(done) = current.take() {
        sections.push(done);
    }
    sections
}

fn is_typesafe_changelog_heading(trimmed: &str) -> bool {
    if trimmed.starts_with("## ") || trimmed.starts_with("### ") {
        return true;
    }
    if let Some(inner) = trimmed
        .strip_prefix("**")
        .and_then(|s| s.strip_suffix("**"))
    {
        return !inner.is_empty() && !inner.contains("**") && !trimmed.starts_with("* ");
    }
    false
}

fn extract_typesafe_changelog_model_id(lines: &[String]) -> Option<String> {
    for line in lines {
        let cleaned = line.trim().trim_start_matches(['*', '-', '•']).trim();
        let lower = cleaned.to_ascii_lowercase();
        if let Some(after) = lower.strip_prefix("model id") {
            let offset = cleaned.len() - after.len();
            let raw_tail = cleaned[offset..].trim_start_matches([':', ' ']);
            for tok in
                raw_tail.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.'))
            {
                let candidate = tok.to_ascii_lowercase();
                if is_explicit_jev_model_id(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn detect_typesafe_entry_deprecation(
    section: &TypeSafeChangelogSection,
    model_id: &str,
    retrieved_at: &str,
) -> Option<(ObservedLifecycle, String, Option<String>, Option<String>)> {
    let heading_lower = section.heading.to_ascii_lowercase();
    let retrieved_date = retrieved_at
        .trim()
        .get(..10)
        .filter(|d| crate::catalog_validate::is_valid_ymd(d));

    for line in &section.lines {
        let plain = strip_typesafe_md_cell(line);
        for sentence in plain.split(". ") {
            let sent = sentence.trim();
            if sent.is_empty() {
                continue;
            }
            let lower = sent.to_ascii_lowercase();
            if lower.contains("not being deprecated")
                || lower.contains("not deprecated")
                || lower.contains("not retiring")
                || lower.contains("remain available")
                || lower.contains("remains available")
                || lower.contains("lifespan")
                || lower.contains("before retiring")
                || lower.contains("notice before")
                || lower.contains("until at least")
            {
                continue;
            }

            let targets_this_model = contains_exact_token(&lower, model_id)
                || (!heading_lower.is_empty()
                    && lower.contains(&heading_lower)
                    && !mentions_other_jev_model(&lower, model_id, &heading_lower));

            if !targets_this_model {
                continue;
            }

            let dates = parse_all_english_or_iso_dates(sent);
            let has_future_date =
                retrieved_date.is_some_and(|rd| dates.iter().any(|d| d.as_str() > rd));
            let has_past_or_current_date =
                retrieved_date.is_some_and(|rd| dates.iter().any(|d| d.as_str() <= rd));

            let is_future_notice = lower.contains("will be retired")
                || lower.contains("will be sunset")
                || lower.contains("will be deprecated")
                || lower.contains("scheduled for deprecation")
                || lower.contains("scheduled to be retired")
                || lower.contains("scheduled for retirement")
                || lower.contains("scheduled to be sunset")
                || lower.contains("deprecating");

            let is_completed_retirement = lower.contains("has been retired")
                || lower.contains("has been sunset")
                || lower.contains("is retired")
                || lower.contains("was retired")
                || lower.contains("was discontinued")
                || lower.contains("has been discontinued")
                || lower.contains("is discontinued")
                || lower.contains("reached end of life")
                || lower.contains("reached end-of-life")
                || lower.contains("is end of life")
                || lower.contains("is end-of-life");

            let has_retirement_wording = lower.contains("retired")
                || lower.contains("retire")
                || lower.contains("sunset")
                || lower.contains("end of life")
                || lower.contains("end-of-life")
                || lower.contains("discontinued");

            let has_deprecation_wording = lower.contains("deprecated")
                || lower.contains("deprecation")
                || lower.contains("deprecate");

            if !has_retirement_wording && !has_deprecation_wording && !is_future_notice {
                continue;
            }

            let lifecycle = if has_future_date || (is_future_notice && !has_past_or_current_date) {
                ObservedLifecycle::Deprecating
            } else if has_retirement_wording
                && (has_past_or_current_date || is_completed_retirement)
            {
                ObservedLifecycle::Retired
            } else if has_retirement_wording {
                ObservedLifecycle::Deprecating
            } else if lower.contains("deprecated") {
                ObservedLifecycle::Deprecated
            } else {
                ObservedLifecycle::Deprecating
            };

            let (dep_date, sun_date) = match lifecycle {
                ObservedLifecycle::Retired => (None, dates.last().cloned()),
                ObservedLifecycle::Deprecated => (dates.first().cloned(), None),
                ObservedLifecycle::Deprecating => {
                    if dates.len() >= 2 && has_deprecation_wording && has_retirement_wording {
                        (dates.first().cloned(), dates.last().cloned())
                    } else if (has_retirement_wording && !has_deprecation_wording)
                        || lower.contains("will be retired")
                        || lower.contains("will be sunset")
                        || lower.contains("scheduled to be retired")
                        || lower.contains("scheduled to be sunset")
                        || lower.contains("scheduled for retirement")
                    {
                        (None, dates.last().cloned())
                    } else {
                        (dates.first().cloned(), None)
                    }
                }
                ObservedLifecycle::Active | ObservedLifecycle::Unknown => (None, None),
            };
            return Some((lifecycle, sent.to_string(), dep_date, sun_date));
        }
    }
    None
}

fn mentions_other_jev_model(lower_sentence: &str, target_id: &str, target_heading: &str) -> bool {
    for tok in lower_sentence.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.'))
    {
        if is_explicit_jev_model_id(tok) && tok != target_id {
            return true;
        }
    }
    // Check "jev X.Y" prose mentions that differ from `target_heading`
    let words: Vec<&str> = lower_sentence.split_whitespace().collect();
    for pair in words.windows(2) {
        if pair[0] == "jev" {
            let ver = pair[1].trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
            if ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let phrase = format!("jev {ver}");
                if phrase != target_heading && !target_id.starts_with(&format!("jev-{ver}")) {
                    return true;
                }
            }
        }
    }
    false
}

fn extract_typesafe_markdown_models(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let ctx = ExtractionContext::new(response, Some(Confidence::Official), None);
    let parsed_doc = parse_typesafe_models_sections(response.body);

    let Some(current_section) = parsed_doc.current_models else {
        return SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset).with_warning(
            "docs.typesafe.ai models.md did not contain an explicit '## Current models' section",
        );
    };

    let Some(table) = extract_first_markdown_table(&current_section.lines) else {
        return SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset).with_warning(
            "'## Current models' section did not contain a Markdown model comparison table",
        );
    };

    let Some((model_id_row_idx, model_id_cells)) =
        table.rows.iter().enumerate().find(|(_, row)| {
            row.first()
                .is_some_and(|label| label.eq_ignore_ascii_case("model id"))
        })
    else {
        return SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset)
            .with_warning("'## Current models' table did not contain a 'Model ID' row");
    };

    let intro_plus_section_lower = format!(
        "{}\n{}",
        parsed_doc.intro_lines.join("\n"),
        current_section.non_code_lines.join("\n")
    )
    .to_ascii_lowercase();
    let section_only_lower = current_section
        .non_code_lines
        .join("\n")
        .to_ascii_lowercase();

    let has_system_one_endpoint = intro_plus_section_lower.contains("/v1/systemone")
        && (intro_plus_section_lower.contains("system one")
            || intro_plus_section_lower.contains("system-one"));
    let has_hosted_api = intro_plus_section_lower.contains("/v1/systemone")
        || intro_plus_section_lower.contains("api.typesafe.ai")
        || intro_plus_section_lower.contains("api usage");
    let has_probabilities = section_only_lower.contains("probabilit");
    let has_jev_family = intro_plus_section_lower.contains("jev");

    let price_bullet = current_section.non_code_lines.iter().find(|line| {
        let lower = strip_typesafe_md_cell(line).to_ascii_lowercase();
        lower.starts_with("* price:")
            || lower.starts_with("- price:")
            || lower.contains("you pay per input token")
            || lower.contains("output tokens are free")
    });
    let price_bullet_input_only = price_bullet.is_some_and(|l| {
        let lower = l.to_ascii_lowercase();
        lower.contains("per input token")
    });
    let price_bullet_output_free = price_bullet.is_some_and(|l| {
        let lower = l.to_ascii_lowercase();
        lower.contains("output tokens are free") || lower.contains("output tokens remain free")
    });

    let callout_text = current_section.callout_lines.join(" ");
    let mut observations = Vec::new();
    let mut seen_ids = HashSet::new();

    for col_idx in 1..table.headers.len() {
        let Some(raw_id_cell) = model_id_cells.get(col_idx) else {
            continue;
        };
        let Some(model_id) = extract_explicit_model_id_cell(raw_id_cell) else {
            continue;
        };
        if !seen_ids.insert(model_id.clone()) {
            continue;
        }

        let mut bundle = ctx.empty_bundle(model_id.clone());
        if let Some(display_name) = table
            .headers
            .get(col_idx)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && !is_typesafe_placeholder(s))
        {
            bundle.display_name = Some(ctx.field(
                FieldState::Known(display_name.to_string()),
                Some(display_name),
                None,
            ));
        }

        if has_jev_family && model_id.starts_with("jev-") {
            bundle.model_family = Some(ctx.field(
                FieldState::Known("jev".to_string()),
                Some("Jev System One model"),
                None,
            ));
        }

        bundle.lifecycle_status = Some(ctx.field(
            FieldState::Known(ObservedLifecycle::Active),
            Some("listed in '## Current models' table"),
            None,
        ));
        bundle.creator_attribution = Some(ctx.field(
            FieldState::Known(TypeSafePublicApiAdapter::creator_attribution()),
            Some("TypeSafe AI first-party docs"),
            None,
        ));

        let mut lts_note: Option<String> = None;
        let mut parsed_input_modalities: Option<(Vec<String>, String)> = None;
        let mut parsed_primitives: Vec<String> = Vec::new();
        let mut parsed_context_window: Option<u64> = None;

        for (row_idx, row) in table.rows.iter().enumerate() {
            if row_idx == model_id_row_idx {
                continue;
            }
            let Some(row_label) = row.first().map(String::as_str) else {
                continue;
            };
            let label_lower = row_label.to_ascii_lowercase();
            let cell = row.get(col_idx).map(String::as_str).unwrap_or("").trim();

            if label_lower.contains("long-term support") || label_lower.contains("lts") {
                if !cell.is_empty() && !is_typesafe_placeholder(cell) {
                    lts_note = Some(cell.to_string());
                }
            } else if label_lower.contains("context length")
                || label_lower.contains("context window")
            {
                if let Some(tokens) = parse_typesafe_context_tokens(cell) {
                    parsed_context_window = Some(tokens);
                    bundle.context_window =
                        Some(ctx.field(FieldState::Known(tokens), Some(cell), None));
                }
            } else if label_lower == "input" || label_lower.contains("input modalit") {
                let inputs = parse_typesafe_input_modalities(cell);
                if !inputs.is_empty() {
                    parsed_input_modalities = Some((inputs, cell.to_string()));
                }
            } else if label_lower.contains("question type") || label_lower.contains("primitive") {
                parsed_primitives = parse_typesafe_primitives(cell);
            } else if label_lower.contains("standard price") || label_lower.contains("price") {
                let pricing_modality = if has_system_one_endpoint {
                    PricingModality::Decision
                } else {
                    PricingModality::Text
                };
                let (route, operation) = if has_system_one_endpoint {
                    (
                        Some("POST /v1/systemone".to_string()),
                        Some("system_one_decision".to_string()),
                    )
                } else {
                    (None, None)
                };

                let cell_lower = cell.to_ascii_lowercase();
                let cell_has_temporal = cell_lower.contains("introductory")
                    || cell_lower.contains("through ")
                    || cell_lower.contains("starting ");
                if cell_has_temporal && parse_english_or_iso_date(cell).is_none() {
                    bundle.pricing_dimensions.push(ctx.field(
                        FieldState::Unknown,
                        Some(cell),
                        Some(
                            "time-limited pricing cell contained temporal wording without a parseable ISO date"
                                .to_string(),
                        ),
                    ));
                    continue;
                }

                match parse_typesafe_callout_for_model(&callout_text, &model_id) {
                    TypeSafeCalloutOutcome::Ambiguous {
                        reason,
                        raw_excerpt,
                    } => {
                        bundle.pricing_dimensions.push(ctx.field(
                            FieldState::Unknown,
                            Some(&raw_excerpt),
                            Some(reason),
                        ));
                    }
                    TypeSafeCalloutOutcome::Parsed(callout) => {
                        let intro_operation = operation
                            .as_ref()
                            .map(|op| format!("{op}_introductory"))
                            .or_else(|| Some("introductory".to_string()));
                        if let (Some(intro_rate), Some(intro_cutoff_date)) =
                            (callout.intro_rate, &callout.intro_cutoff_date)
                            && let Ok(denom) = Denomination::iso_currency("USD")
                        {
                            let intro_notes =
                                format!("Introductory rate through {intro_cutoff_date} UTC");
                            bundle.pricing_dimensions.push(ctx.field(
                                FieldState::Known(PricingDimensionObservation {
                                    seller_id: TYPESAFE_PROVIDER_ID.to_string(),
                                    seller_role: Some(SellerRole::Creator),
                                    route: route.clone(),
                                    operation: intro_operation.clone(),
                                    effective_from: None,
                                    effective_until: Some(intro_cutoff_date.clone()),
                                    meter: BillingMeter::InputTokens,
                                    direction: BillingDirection::Input,
                                    modality: pricing_modality,
                                    state: ComponentState::KnownPrice,
                                    rate: Some(intro_rate),
                                    denomination: Some(denom.clone()),
                                    scale: Some(BillingScale::per_million_tokens()),
                                    qualifiers: BillingQualifiers {
                                        tier_name: Some("introductory".to_string()),
                                        notes: Some(intro_notes),
                                        ..Default::default()
                                    },
                                }),
                                Some(&callout.raw_excerpt),
                                None,
                            ));

                            if price_bullet_output_free {
                                bundle.pricing_dimensions.push(ctx.field(
                                    FieldState::Known(PricingDimensionObservation {
                                        seller_id: TYPESAFE_PROVIDER_ID.to_string(),
                                        seller_role: Some(SellerRole::Creator),
                                        route: route.clone(),
                                        operation: intro_operation,
                                        effective_from: None,
                                        effective_until: Some(intro_cutoff_date.clone()),
                                        meter: BillingMeter::OutputTokens,
                                        direction: BillingDirection::Output,
                                        modality: pricing_modality,
                                        state: ComponentState::KnownFree,
                                        rate: Some(ExactDecimal::ZERO),
                                        denomination: Some(denom),
                                        scale: Some(BillingScale::per_one(BillingUnitKind::Tokens)),
                                        qualifiers: BillingQualifiers {
                                            tier_name: Some("introductory".to_string()),
                                            notes: Some(
                                                "You pay per input token. Output tokens are free."
                                                    .to_string(),
                                            ),
                                            ..Default::default()
                                        },
                                    }),
                                    price_bullet.map(String::as_str),
                                    None,
                                ));
                            }
                        }

                        if price_bullet_input_only
                            && let Some((rate, denom, scale)) =
                                parse_typesafe_standard_price(row_label, cell)
                        {
                            let std_notes = callout
                                .standard_start_note
                                .clone()
                                .unwrap_or_else(|| format!("Standard rate ({row_label}: {cell})"));
                            bundle.pricing_dimensions.push(ctx.field(
                                FieldState::Known(PricingDimensionObservation {
                                    seller_id: TYPESAFE_PROVIDER_ID.to_string(),
                                    seller_role: Some(SellerRole::Creator),
                                    route: route.clone(),
                                    operation: operation.clone(),
                                    effective_from: callout.standard_start_date.clone(),
                                    effective_until: None,
                                    meter: BillingMeter::InputTokens,
                                    direction: BillingDirection::Input,
                                    modality: pricing_modality,
                                    state: ComponentState::KnownPrice,
                                    rate: Some(rate),
                                    denomination: Some(denom),
                                    scale: Some(scale),
                                    qualifiers: BillingQualifiers {
                                        tier_name: Some("standard".to_string()),
                                        notes: Some(std_notes),
                                        ..Default::default()
                                    },
                                }),
                                Some(cell),
                                None,
                            ));

                            if price_bullet_output_free
                                && let Ok(out_denom) = Denomination::iso_currency("USD")
                            {
                                bundle.pricing_dimensions.push(ctx.field(
                                    FieldState::Known(PricingDimensionObservation {
                                        seller_id: TYPESAFE_PROVIDER_ID.to_string(),
                                        seller_role: Some(SellerRole::Creator),
                                        route,
                                        operation,
                                        effective_from: callout.standard_start_date,
                                        effective_until: None,
                                        meter: BillingMeter::OutputTokens,
                                        direction: BillingDirection::Output,
                                        modality: pricing_modality,
                                        state: ComponentState::KnownFree,
                                        rate: Some(ExactDecimal::ZERO),
                                        denomination: Some(out_denom),
                                        scale: Some(BillingScale::per_one(BillingUnitKind::Tokens)),
                                        qualifiers: BillingQualifiers {
                                            tier_name: Some("standard".to_string()),
                                            notes: Some(
                                                "You pay per input token. Output tokens are free."
                                                    .to_string(),
                                            ),
                                            ..Default::default()
                                        },
                                    }),
                                    price_bullet.map(String::as_str),
                                    None,
                                ));
                            }
                        } else if !cell.is_empty() && !is_typesafe_placeholder(cell) {
                            bundle.pricing_dimensions.push(
                                ctx.field(
                                    FieldState::Unknown,
                                    Some(cell),
                                    Some(
                                        "standard price cell lacked unambiguous direction or scale"
                                            .to_string(),
                                    ),
                                ),
                            );
                        }
                    }
                    TypeSafeCalloutOutcome::None => {
                        if price_bullet_input_only
                            && let Some((rate, denom, scale)) =
                                parse_typesafe_standard_price(row_label, cell)
                        {
                            let std_notes = format!("Standard rate ({row_label}: {cell})");
                            bundle.pricing_dimensions.push(ctx.field(
                                FieldState::Known(PricingDimensionObservation {
                                    seller_id: TYPESAFE_PROVIDER_ID.to_string(),
                                    seller_role: Some(SellerRole::Creator),
                                    route: route.clone(),
                                    operation: operation.clone(),
                                    effective_from: None,
                                    effective_until: None,
                                    meter: BillingMeter::InputTokens,
                                    direction: BillingDirection::Input,
                                    modality: pricing_modality,
                                    state: ComponentState::KnownPrice,
                                    rate: Some(rate),
                                    denomination: Some(denom),
                                    scale: Some(scale),
                                    qualifiers: BillingQualifiers {
                                        notes: Some(std_notes),
                                        ..Default::default()
                                    },
                                }),
                                Some(cell),
                                None,
                            ));
                        } else if !cell.is_empty() && !is_typesafe_placeholder(cell) {
                            bundle.pricing_dimensions.push(
                                ctx.field(
                                    FieldState::Unknown,
                                    Some(cell),
                                    Some(
                                        "standard price cell lacked unambiguous direction or scale"
                                            .to_string(),
                                    ),
                                ),
                            );
                        }

                        if price_bullet_output_free
                            && let Ok(denom) = Denomination::iso_currency("USD")
                        {
                            bundle.pricing_dimensions.push(
                                ctx.field(
                                    FieldState::Known(PricingDimensionObservation {
                                        seller_id: TYPESAFE_PROVIDER_ID.to_string(),
                                        seller_role: Some(SellerRole::Creator),
                                        route,
                                        operation,
                                        effective_from: None,
                                        effective_until: None,
                                        meter: BillingMeter::OutputTokens,
                                        direction: BillingDirection::Output,
                                        modality: pricing_modality,
                                        state: ComponentState::KnownFree,
                                        rate: Some(ExactDecimal::ZERO),
                                        denomination: Some(denom),
                                        scale: Some(BillingScale::per_one(BillingUnitKind::Tokens)),
                                        qualifiers: BillingQualifiers {
                                            notes: Some(
                                                "You pay per input token. Output tokens are free."
                                                    .to_string(),
                                            ),
                                            ..Default::default()
                                        },
                                    }),
                                    price_bullet.map(String::as_str),
                                    None,
                                ),
                            );
                        }
                    }
                }
            }
        }

        if has_system_one_endpoint {
            bundle.endpoint_family = Some(ctx.field(
                FieldState::Known("decisions".to_string()),
                Some("POST /v1/systemone"),
                None,
            ));
        }

        if let Some((inputs, raw_inputs)) = &parsed_input_modalities {
            let output = if has_system_one_endpoint {
                vec!["decision".to_string()]
            } else {
                Vec::new()
            };
            bundle.modalities = Some(ctx.field(
                FieldState::Known(ObservedModalities {
                    input: inputs.clone(),
                    output,
                }),
                Some(raw_inputs),
                None,
            ));
        }

        if has_system_one_endpoint || !parsed_primitives.is_empty() {
            let native_name = if intro_plus_section_lower.contains("system one") {
                Some("System One".to_string())
            } else {
                None
            };
            let endpoints = if has_system_one_endpoint {
                vec!["POST /v1/systemone".to_string()]
            } else {
                Vec::new()
            };
            let availability = if has_hosted_api {
                Some("hosted_api".to_string())
            } else {
                None
            };
            let supported_input_modalities = parsed_input_modalities.map(|(inputs, _)| inputs);
            let probabilities_supported = if has_probabilities { Some(true) } else { None };
            let excerpt = if parsed_primitives.is_empty() {
                "POST /v1/systemone".to_string()
            } else {
                format!("Question types: {}", parsed_primitives.join(", "))
            };
            bundle.decision_api = Some(ctx.field(
                FieldState::Known(ObservedDecisionApi {
                    native: true,
                    native_name,
                    endpoints,
                    availability,
                    primitives: parsed_primitives,
                    supported_input_modalities,
                    max_questions_per_request: None,
                    context_window: parsed_context_window,
                    probabilities_supported,
                    confidence_semantics: None,
                    base_model_lineage: None,
                    notes: lts_note,
                }),
                Some(&excerpt),
                None,
            ));
        }

        finalize_unsupported_fields(&mut bundle);
        observations.push(bundle);
    }

    let claim = if observations.is_empty() {
        SourceCoverageClaim::PartialOrSubset
    } else {
        SourceCoverageClaim::EnumeratedListedModelsOnly
    };
    let mut output = SourceExtractionOutput::new(claim);
    output.observations = observations;
    output
}

#[derive(Default)]
struct TypeSafeModelsSection {
    lines: Vec<String>,
    non_code_lines: Vec<String>,
    callout_lines: Vec<String>,
}

#[derive(Default)]
struct TypeSafeParsedDoc {
    intro_lines: Vec<String>,
    current_models: Option<TypeSafeModelsSection>,
}

fn parse_typesafe_models_sections(body: &str) -> TypeSafeParsedDoc {
    let mut doc = TypeSafeParsedDoc::default();
    let mut in_fence = false;
    let mut in_current_models = false;
    let mut seen_any_h2 = false;
    let mut section = TypeSafeModelsSection::default();

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            if in_current_models {
                section.lines.push(trimmed.to_string());
            }
            continue;
        }
        if !in_fence && let Some(heading_text) = trimmed.strip_prefix("## ") {
            seen_any_h2 = true;
            if in_current_models {
                doc.current_models = Some(section);
                break;
            }
            if heading_text.trim().eq_ignore_ascii_case("current models") {
                in_current_models = true;
                section = TypeSafeModelsSection::default();
            }
            continue;
        }
        if !seen_any_h2 && !in_fence && !trimmed.is_empty() {
            doc.intro_lines.push(trimmed.to_string());
        } else if in_current_models {
            section.lines.push(trimmed.to_string());
            if !in_fence && !trimmed.is_empty() {
                section.non_code_lines.push(trimmed.to_string());
                if let Some(quoted) = trimmed.strip_prefix('>') {
                    let q = quoted.trim();
                    if !q.is_empty() && !q.starts_with("[!") {
                        section.callout_lines.push(q.to_string());
                    }
                }
            }
        }
    }

    if in_current_models && doc.current_models.is_none() {
        doc.current_models = Some(section);
    }
    doc
}

struct TypeSafeMarkdownTable {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn extract_first_markdown_table(lines: &[String]) -> Option<TypeSafeMarkdownTable> {
    let mut i = 0;
    while i + 2 < lines.len() {
        let Some(headers) = split_typesafe_md_row(&lines[i]) else {
            i += 1;
            continue;
        };
        let Some(sep) = split_typesafe_md_row(&lines[i + 1]) else {
            i += 1;
            continue;
        };
        if !is_typesafe_md_separator(&sep) {
            i += 1;
            continue;
        }
        let mut rows = Vec::new();
        let mut j = i + 2;
        while j < lines.len() {
            let Some(cells) = split_typesafe_md_row(&lines[j]) else {
                break;
            };
            rows.push(cells);
            j += 1;
        }
        if !rows.is_empty() {
            return Some(TypeSafeMarkdownTable { headers, rows });
        }
        i = j;
    }
    None
}

fn split_typesafe_md_row(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') || !trimmed.contains('|') {
        return None;
    }
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let cells: Vec<String> = inner.split('|').map(strip_typesafe_md_cell).collect();
    if cells.len() < 2 { None } else { Some(cells) }
}

fn strip_typesafe_md_cell(raw: &str) -> String {
    let mut s = raw.trim().replace("\\$", "$");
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
    s.replace('`', "")
        .replace("**", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_typesafe_md_separator(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty() && t.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
        })
}

fn is_typesafe_placeholder(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "" | "-" | "—" | "–" | "n/a" | "na" | "none")
}

fn is_explicit_jev_model_id(s: &str) -> bool {
    s.starts_with("jev-")
        && s.strip_prefix("jev-")
            .is_some_and(|rest| rest.chars().next().is_some_and(|c| c.is_ascii_digit()))
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_')
        })
}

fn extract_explicit_model_id_cell(cell: &str) -> Option<String> {
    let trimmed = cell.trim().trim_matches('`').trim();
    if trimmed.is_empty() || is_typesafe_placeholder(trimmed) {
        return None;
    }
    let token = trimmed.split_whitespace().next()?.to_ascii_lowercase();
    if token.len() <= 80
        && token
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && token.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_')
        })
    {
        Some(token)
    } else {
        None
    }
}

fn contains_exact_token(haystack_lower: &str, token_lower: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack_lower[start..].find(token_lower) {
        let pos = start + rel;
        let left_ok = pos == 0
            || !bytes[pos - 1].is_ascii_alphanumeric()
                && !matches!(bytes[pos - 1], b'-' | b'.' | b'_');
        let end = pos + token_lower.len();
        let right_ok = end == bytes.len()
            || !bytes[end].is_ascii_alphanumeric() && !matches!(bytes[end], b'-' | b'.' | b'_');
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
        while start < bytes.len() && !haystack_lower.is_char_boundary(start) {
            start += 1;
        }
    }
    false
}

fn parse_typesafe_context_tokens(cell: &str) -> Option<u64> {
    if is_typesafe_placeholder(cell) {
        return None;
    }
    let segments: Vec<&str> = cell.split('/').map(str::trim).collect();
    let target = segments
        .iter()
        .copied()
        .find(|seg| seg.to_ascii_lowercase().contains("per-request"))
        .or_else(|| segments.first().copied())?;

    for tok in target.split_whitespace() {
        let cleaned = tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ',')
            .replace(',', "");
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        if let Some(num_str) = lower.strip_suffix('k')
            && let Ok(n) = num_str.parse::<u64>()
            && n > 0
        {
            return n.checked_mul(1024);
        }
        if let Some(num_str) = lower.strip_suffix('m')
            && let Ok(n) = num_str.parse::<u64>()
            && n > 0
        {
            return n.checked_mul(1024 * 1024);
        }
        if lower.bytes().all(|b| b.is_ascii_digit())
            && let Ok(n) = lower.parse::<u64>()
            && n > 0
        {
            return Some(n);
        }
    }
    None
}

fn parse_typesafe_input_modalities(cell: &str) -> Vec<String> {
    if is_typesafe_placeholder(cell) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for raw in cell.split([',', '/', ';']).flat_map(str::split_whitespace) {
        let tok = raw
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase();
        let mapped = match tok.as_str() {
            "text" => Some("text"),
            "image" | "images" | "vision" => Some("image"),
            "json" => Some("json"),
            "audio" => Some("audio"),
            "video" => Some("video"),
            "file" | "files" => Some("file"),
            _ => None,
        };
        if let Some(m) = mapped
            && !out.iter().any(|existing| existing == m)
        {
            out.push(m.to_string());
        }
    }
    out
}

fn parse_typesafe_primitives(cell: &str) -> Vec<String> {
    if is_typesafe_placeholder(cell) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for raw in cell.split([',', '/', ';']).flat_map(str::split_whitespace) {
        let tok = raw
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase();
        if matches!(
            tok.as_str(),
            "choice" | "score" | "noul" | "box" | "span" | "predicate" | "boolean"
        ) && !out.iter().any(|existing| existing == &tok)
        {
            out.push(tok);
        }
    }
    out
}

fn parse_typesafe_standard_price(
    row_label: &str,
    cell: &str,
) -> Option<(ExactDecimal, Denomination, BillingScale)> {
    if is_typesafe_placeholder(cell) {
        return None;
    }

    let label_scope = match (row_label.find('('), row_label.rfind(')')) {
        (Some(open), Some(close)) if close > open => &row_label[open + 1..close],
        _ => row_label,
    };
    let scale_denoms: Vec<u64> = label_scope
        .split('/')
        .filter_map(|part| {
            let lower = part.trim().to_ascii_lowercase();
            if lower.contains("btok") || lower.contains("billion") {
                Some(1_000_000_000)
            } else if lower.contains("mtok") || lower.contains("million") || lower.contains("1m") {
                Some(1_000_000)
            } else if lower.contains("ktok") || lower.contains("thousand") || lower.contains("1k") {
                Some(1_000)
            } else {
                None
            }
        })
        .collect();

    let clean_cell = cell.replace("\\$", "$");
    let price_parts: Vec<&str> = clean_cell
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    if scale_denoms.is_empty() || scale_denoms.len() != price_parts.len() {
        return None;
    }

    let mut parsed_pairs: Vec<(ExactDecimal, Denomination, u64)> = Vec::new();
    for (&denom_val, price_part) in scale_denoms.iter().zip(price_parts.iter()) {
        let (rate, denom) = parse_dollar_rate_token(price_part)?;
        parsed_pairs.push((rate, denom, denom_val));
    }

    // Verify consistency if multiple scales (e.g. per Btok / per Mtok) are given.
    let (first_rate, first_denom, first_scale) = &parsed_pairs[0];
    for (rate, denom, scale_val) in &parsed_pairs[1..] {
        if denom != first_denom {
            return None;
        }
        if !matches!(
            first_rate.cmp_rescaled(rate, u128::from(*scale_val), u128::from(*first_scale)),
            Ok(std::cmp::Ordering::Equal)
        ) {
            return None;
        }
    }

    let (chosen_rate, chosen_denom, chosen_scale) = parsed_pairs
        .iter()
        .find(|(_, _, d)| *d == 1_000_000)
        .cloned()
        .unwrap_or_else(|| parsed_pairs[0].clone());

    let scale = BillingScale::new(chosen_scale, BillingUnitKind::Tokens).ok()?;
    Some((chosen_rate, chosen_denom, scale))
}

fn parse_dollar_rate_token(raw: &str) -> Option<(ExactDecimal, Denomination)> {
    let trimmed = raw.trim();
    let num_part = trimmed.strip_prefix('$')?.trim();
    if num_part.is_empty() || !num_part.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let rate = ExactDecimal::parse(num_part).ok()?;
    if rate.is_zero() {
        return None;
    }
    let denom = Denomination::iso_currency("USD").ok()?;
    Some((rate, denom))
}

struct TypeSafeCalloutPricing {
    intro_rate: Option<ExactDecimal>,
    intro_cutoff_date: Option<String>,
    standard_start_date: Option<String>,
    standard_start_note: Option<String>,
    raw_excerpt: String,
}

enum TypeSafeCalloutOutcome {
    None,
    Parsed(TypeSafeCalloutPricing),
    Ambiguous { reason: String, raw_excerpt: String },
}

fn slice_temporal_clause<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let lower = text.to_ascii_lowercase();
    let idx = lower.find(marker)?;
    let tail = &text[idx + marker.len()..];
    let tail_lower = tail.to_ascii_lowercase();
    let mut end = tail.len();
    for stop in [". ", ";", "\n", "starting ", "through ", "until "] {
        if let Some(pos) = tail_lower.find(stop) {
            end = end.min(pos);
        }
    }
    Some(tail[..end].trim())
}

fn parse_typesafe_callout_for_model(callout_text: &str, model_id: &str) -> TypeSafeCalloutOutcome {
    let clean = strip_typesafe_md_cell(callout_text);
    let lower_full = clean.to_ascii_lowercase();
    if !contains_exact_token(&lower_full, model_id) {
        return TypeSafeCalloutOutcome::None;
    }

    let has_intro_or_through =
        lower_full.contains("introductory") || lower_full.contains("through ");
    let has_starting_temporal = lower_full.contains("starting ");

    if !has_intro_or_through && !has_starting_temporal {
        return TypeSafeCalloutOutcome::None;
    }

    let mut intro_rate: Option<ExactDecimal> = None;
    let mut intro_cutoff_date: Option<String> = None;
    let mut standard_start_date: Option<String> = None;
    let mut standard_start_note: Option<String> = None;

    for sentence in clean.split(". ") {
        let s_lower = sentence.to_ascii_lowercase();
        if s_lower.contains("introductory rate")
            && contains_exact_token(&s_lower, model_id)
            && s_lower.contains("per million input tokens")
            && let Some(rate) = extract_first_dollar_decimal(sentence)
        {
            intro_rate = Some(rate);
            if let Some(clause) = slice_temporal_clause(sentence, "through ") {
                intro_cutoff_date = parse_english_or_iso_date(clause);
            }
        }
        if s_lower.contains("standard rate")
            && s_lower.contains("per million input tokens")
            && let Some(clause) = slice_temporal_clause(sentence, "starting ")
        {
            let tail = clause.trim_end_matches('.');
            if let Some(start_date) = parse_english_or_iso_date(tail) {
                let utc_time = if tail.to_ascii_lowercase().contains("00:00 utc") {
                    " 00:00 UTC"
                } else if tail.to_ascii_lowercase().contains("utc") {
                    " UTC"
                } else {
                    ""
                };
                standard_start_date = Some(start_date.clone());
                standard_start_note =
                    Some(format!("Standard rate starting {start_date}{utc_time}."));
            }
        }
    }

    if intro_cutoff_date.is_none()
        && let Some(clause) = slice_temporal_clause(&clean, "through ")
    {
        intro_cutoff_date = parse_english_or_iso_date(clause);
    }

    if standard_start_date.is_none()
        && let Some(clause) = slice_temporal_clause(&clean, "starting ")
    {
        let tail = clause.trim_end_matches('.');
        if let Some(start_date) = parse_english_or_iso_date(tail) {
            let utc_time = if tail.to_ascii_lowercase().contains("00:00 utc") {
                " 00:00 UTC"
            } else if tail.to_ascii_lowercase().contains("utc") {
                " UTC"
            } else {
                ""
            };
            standard_start_date = Some(start_date.clone());
            standard_start_note = Some(format!("Standard rate starting {start_date}{utc_time}."));
        }
    }

    if has_intro_or_through && intro_rate.is_none() {
        return TypeSafeCalloutOutcome::Ambiguous {
            reason: "time-limited introductory pricing callout lacked unambiguous rate".to_string(),
            raw_excerpt: clean,
        };
    }

    if has_intro_or_through && intro_cutoff_date.is_none() {
        return TypeSafeCalloutOutcome::Ambiguous {
            reason: "time-limited introductory pricing lacked parseable effective_until date"
                .to_string(),
            raw_excerpt: clean,
        };
    }

    if has_starting_temporal && standard_start_date.is_none() {
        return TypeSafeCalloutOutcome::Ambiguous {
            reason: "time-bounded standard pricing lacked parseable effective_from date"
                .to_string(),
            raw_excerpt: clean,
        };
    }

    if let (Some(intro_cutoff), Some(std_start)) = (&intro_cutoff_date, &standard_start_date)
        && intro_cutoff > std_start
    {
        return TypeSafeCalloutOutcome::Ambiguous {
            reason: "introductory effective_until date is after standard effective_from date"
                .to_string(),
            raw_excerpt: clean,
        };
    }

    TypeSafeCalloutOutcome::Parsed(TypeSafeCalloutPricing {
        intro_rate,
        intro_cutoff_date,
        standard_start_date,
        standard_start_note,
        raw_excerpt: clean,
    })
}

fn extract_first_dollar_decimal(text: &str) -> Option<ExactDecimal> {
    let clean = text.replace("\\$", "$");
    for tok in clean.split_whitespace() {
        let stripped = tok.trim_end_matches([',', '.', ';', ')']);
        if let Some((rate, _)) = parse_dollar_rate_token(stripped) {
            return Some(rate);
        }
    }
    None
}

fn parse_english_or_iso_date(text: &str) -> Option<String> {
    parse_all_english_or_iso_dates(text).into_iter().next()
}

fn parse_all_english_or_iso_dates(text: &str) -> Vec<String> {
    let mut matches: Vec<(usize, String)> = Vec::new();
    let bytes = text.as_bytes();

    // Match YYYY-MM-DD spans with their byte offsets.
    let mut i = 0usize;
    while i + 10 <= bytes.len() {
        if bytes[i..i + 4].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 4] == b'-'
            && bytes[i + 5..i + 7].iter().all(|b| b.is_ascii_digit())
            && bytes[i + 7] == b'-'
            && bytes[i + 8..i + 10].iter().all(|b| b.is_ascii_digit())
        {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let right_ok = i + 10 == bytes.len() || !bytes[i + 10].is_ascii_digit();
            if left_ok && right_ok {
                let candidate = &text[i..i + 10];
                if crate::catalog_validate::is_valid_ymd(candidate) {
                    matches.push((i, candidate.to_string()));
                    i += 10;
                    continue;
                }
            }
        }
        i += 1;
    }

    // Match "Month DD, YYYY" with byte offset of the month token.
    let mut token_spans: Vec<(usize, &str)> = Vec::new();
    let mut in_tok = false;
    let mut tok_start = 0usize;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if in_tok {
                token_spans.push((tok_start, &text[tok_start..idx]));
                in_tok = false;
            }
        } else if !in_tok {
            tok_start = idx;
            in_tok = true;
        }
    }
    if in_tok {
        token_spans.push((tok_start, &text[tok_start..]));
    }

    for win in token_spans.windows(3) {
        let month_tok = win[0].1.trim_matches(|c: char| !c.is_ascii_alphabetic());
        let Some(month) = parse_english_month(month_tok) else {
            continue;
        };
        let day_tok = win[1].1.trim_matches(|c: char| !c.is_ascii_digit());
        let year_tok = win[2].1.trim_matches(|c: char| !c.is_ascii_digit());
        if let (Ok(day), Ok(year)) = (day_tok.parse::<u32>(), year_tok.parse::<u32>())
            && (2000..=2100).contains(&year)
        {
            let formatted = format!("{year:04}-{month:02}-{day:02}");
            if crate::catalog_validate::is_valid_ymd(&formatted) {
                matches.push((win[0].0, formatted));
            }
        }
    }

    matches.sort_by_key(|(pos, _)| *pos);
    let mut out = Vec::new();
    for (_, date) in matches {
        if !out.contains(&date) {
            out.push(date);
        }
    }
    out
}

fn parse_english_month(raw: &str) -> Option<u32> {
    match raw.to_ascii_lowercase().as_str() {
        "january" | "jan" => Some(1),
        "february" | "feb" => Some(2),
        "march" | "mar" => Some(3),
        "april" | "apr" => Some(4),
        "may" => Some(5),
        "june" | "jun" => Some(6),
        "july" | "jul" => Some(7),
        "august" | "aug" => Some(8),
        "september" | "sep" | "sept" => Some(9),
        "october" | "oct" => Some(10),
        "november" | "nov" => Some(11),
        "december" | "dec" => Some(12),
        _ => None,
    }
}

struct ExtractionContext<'a> {
    source_id: &'a str,
    provider_id: &'a str,
    source_url: String,
    source_kind: SourceKind,
    retrieved_at: &'a str,
    parser_id: &'a str,
    parser_version: &'a str,
    confidence: Confidence,
    creator_attribution: Option<CreatorAttribution>,
}

impl<'a> ExtractionContext<'a> {
    fn new(
        response: &'a SourceResponse<'_>,
        confidence_override: Option<Confidence>,
        creator_attribution: Option<&CreatorAttribution>,
    ) -> Self {
        let confidence = confidence_override.unwrap_or_else(|| {
            if response.source.kind == SourceKind::LegacySpider {
                Confidence::Unknown
            } else {
                match response.source.authority {
                    SourceAuthority::FirstPartyCreator => Confidence::Official,
                    SourceAuthority::MixedCreatorHostPlatform => Confidence::Inferred,
                    SourceAuthority::ThirdPartyHostExcluded | SourceAuthority::Unverified => {
                        Confidence::Unknown
                    }
                }
            }
        });

        Self {
            source_id: &response.source.source_id,
            provider_id: &response.source.provider_id,
            source_url: effective_source_url(response).to_string(),
            source_kind: response.source.kind,
            retrieved_at: response.retrieved_at,
            parser_id: &response.source.parser_id,
            parser_version: &response.source.parser_version,
            confidence,
            creator_attribution: creator_attribution.cloned(),
        }
    }

    fn field<T>(
        &self,
        state: FieldState<T>,
        raw_excerpt: Option<&str>,
        unsupported_reason: Option<String>,
    ) -> ObservedField<T> {
        self.field_with_confidence(state, raw_excerpt, unsupported_reason, self.confidence)
    }

    fn field_with_confidence<T>(
        &self,
        state: FieldState<T>,
        raw_excerpt: Option<&str>,
        unsupported_reason: Option<String>,
        confidence: Confidence,
    ) -> ObservedField<T> {
        let bounded = raw_excerpt.map(bound_excerpt).filter(|s| !s.is_empty());
        ObservedField {
            state,
            raw_excerpt: bounded,
            source_id: self.source_id.to_string(),
            source_url: self.source_url.clone(),
            source_kind: self.source_kind,
            retrieved_at: self.retrieved_at.to_string(),
            parser_id: self.parser_id.to_string(),
            parser_version: self.parser_version.to_string(),
            confidence,
            unsupported_reason,
        }
    }

    fn empty_bundle(&self, model_id: String) -> ModelObservationBundle {
        let creator_attribution = self.creator_attribution.as_ref().map(|attr| {
            let excerpt = format!(
                "creator={} authority={}",
                attr.claimed_creator, attr.authority
            );
            self.field(FieldState::Known(attr.clone()), Some(&excerpt), None)
        });

        ModelObservationBundle {
            provider: self.provider_id.to_string(),
            model_id,
            source_id: self.source_id.to_string(),
            source_url: self.source_url.clone(),
            source_kind: self.source_kind,
            retrieved_at: self.retrieved_at.to_string(),
            parser_id: self.parser_id.to_string(),
            parser_version: self.parser_version.to_string(),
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
            creator_attribution,
            unsupported_fields: Vec::new(),
        }
    }
}

fn effective_source_url<'a>(response: &'a SourceResponse<'_>) -> &'a str {
    let trimmed = response.final_url.trim();
    if trimmed.is_empty() {
        response.requested_url
    } else {
        trimmed
    }
}

fn looks_non_json_payload(response: &SourceResponse<'_>) -> bool {
    if let Some(ct) = response.content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return true;
        }
    }
    let trimmed = response.body.trim_start();
    !trimmed.starts_with('{') && !trimmed.starts_with('[')
}

fn bounded_limit(configured: usize, default_val: usize, hard_max: usize) -> usize {
    if configured == 0 {
        default_val.min(hard_max)
    } else {
        configured.min(hard_max)
    }
}

fn resolve_model_list_array<'a>(
    root: &'a Value,
    items_pointer: Option<&str>,
) -> Result<&'a [Value]> {
    if let Some(ptr) = items_pointer {
        let target = root
            .pointer(ptr)
            .with_context(|| format!("items_pointer '{ptr}' not found in JSON payload"))?;
        return target
            .as_array()
            .map(Vec::as_slice)
            .with_context(|| format!("items_pointer '{ptr}' did not resolve to a JSON array"));
    }

    if let Some(arr) = root.as_array() {
        return Ok(arr.as_slice());
    }
    if let Some(arr) = root.pointer("/data").and_then(Value::as_array) {
        return Ok(arr.as_slice());
    }
    if let Some(arr) = root.pointer("/models").and_then(Value::as_array) {
        return Ok(arr.as_slice());
    }

    anyhow::bail!("JSON payload does not contain a root array, '/data' array, or '/models' array")
}

fn resolve_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(root);
    }
    if path.starts_with('/') {
        return root.pointer(path);
    }
    let obj = root.as_object()?;
    if let Some(direct) = obj.get(path) {
        return Some(direct);
    }
    if path.contains('.') {
        let mut current = root;
        for segment in path.split('.') {
            current = current.as_object()?.get(segment)?;
        }
        return Some(current);
    }
    None
}

fn extract_single_list_item(
    item: &Value,
    config: &StructuredJsonListConfig,
    ctx: &ExtractionContext<'_>,
) -> Option<ModelObservationBundle> {
    let model_id = resolve_json_path(item, &config.id_field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let mut bundle = ctx.empty_bundle(model_id.clone());

    bundle.display_name = extract_optional_string_field(
        item,
        config.display_name_field.as_deref(),
        FieldCapability::DisplayName,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.model_family = extract_optional_string_field(
        item,
        config.family_field.as_deref(),
        FieldCapability::ModelFamily,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.replacement = extract_optional_string_field(
        item,
        config.replacement_field.as_deref(),
        FieldCapability::Replacement,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.context_window = extract_optional_positive_u64_field(
        item,
        config.context_window_field.as_deref(),
        FieldCapability::ContextWindow,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.max_output_tokens = extract_optional_positive_u64_field(
        item,
        config.max_output_tokens_field.as_deref(),
        FieldCapability::MaxOutputTokens,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.lifecycle_status = extract_lifecycle_field(
        item,
        config.lifecycle_field.as_deref(),
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.release_date = extract_optional_string_field(
        item,
        config.release_date_field.as_deref(),
        FieldCapability::ReleaseDate,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.deprecation_date = extract_optional_string_field(
        item,
        config.deprecation_date_field.as_deref(),
        FieldCapability::DeprecationDate,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.sunset_date = extract_optional_string_field(
        item,
        config.sunset_date_field.as_deref(),
        FieldCapability::SunsetDate,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.aliases = extract_aliases_field(
        item,
        config.aliases_field.as_deref(),
        &model_id,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.modalities =
        extract_modalities_fields(item, config, ctx, &mut bundle.unsupported_fields);
    bundle.capabilities = extract_capabilities_field(
        item,
        config.capabilities_field.as_deref(),
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.parameters = extract_parameters_field(
        item,
        config.parameters_field.as_deref(),
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.endpoint_family = extract_optional_string_field(
        item,
        config.endpoint_family_field.as_deref(),
        FieldCapability::EndpointFamily,
        ctx,
        &mut bundle.unsupported_fields,
    );
    bundle.pricing_dimensions =
        extract_item_pricing(item, config, ctx, &mut bundle.unsupported_fields);

    finalize_unsupported_fields(&mut bundle);
    Some(bundle)
}

fn value_excerpt(value: &Value) -> String {
    match value {
        Value::String(s) => bound_excerpt(s),
        other => bound_excerpt(&other.to_string()),
    }
}

fn extract_optional_string_field(
    item: &Value,
    field_path: Option<&str>,
    capability: FieldCapability,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Option<ObservedField<String>> {
    let path = field_path?;
    let val = resolve_json_path(item, path)?;
    let excerpt = value_excerpt(val);
    match val.as_str().map(str::trim) {
        Some(s) if !s.is_empty() => {
            Some(ctx.field(FieldState::Known(s.to_string()), Some(&excerpt), None))
        }
        _ => {
            let reason = format!("{capability} field '{path}' is empty, null, or non-string");
            unsupported.push((capability, reason.clone()));
            Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)))
        }
    }
}

fn extract_optional_positive_u64_field(
    item: &Value,
    field_path: Option<&str>,
    capability: FieldCapability,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Option<ObservedField<u64>> {
    let path = field_path?;
    let val = resolve_json_path(item, path)?;
    let excerpt = value_excerpt(val);
    match parse_positive_u64(val) {
        Ok(num) => Some(ctx.field(FieldState::Known(num), Some(&excerpt), None)),
        Err(reason) => {
            let msg = format!("{capability} field '{path}': {reason}");
            unsupported.push((capability, msg.clone()));
            Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(msg)))
        }
    }
}

fn parse_positive_u64(val: &Value) -> std::result::Result<u64, &'static str> {
    if let Some(n) = val.as_u64() {
        return if n > 0 {
            Ok(n)
        } else {
            Err("reported zero token limit; treated as unknown")
        };
    }
    if val.as_i64().is_some_and(|n| n < 0) {
        return Err("reported negative token limit; treated as unknown");
    }
    Err("expected positive integer")
}

fn extract_lifecycle_field(
    item: &Value,
    field_path: Option<&str>,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Option<ObservedField<ObservedLifecycle>> {
    let path = field_path?;
    let val = resolve_json_path(item, path)?;
    let excerpt = value_excerpt(val);
    if let Some(is_deprecated) = val.as_bool() {
        return if is_deprecated {
            Some(ctx.field(
                FieldState::Known(ObservedLifecycle::Deprecated),
                Some(&excerpt),
                None,
            ))
        } else {
            let reason = format!(
                "lifecycle field '{path}' boolean false does not distinguish active vs unknown"
            );
            unsupported.push((FieldCapability::LifecycleStatus, reason.clone()));
            Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)))
        };
    }

    let Some(raw_str) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        let reason = format!("lifecycle field '{path}' is empty or non-string");
        unsupported.push((FieldCapability::LifecycleStatus, reason.clone()));
        return Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)));
    };

    let parsed = parse_lifecycle_str(raw_str);
    if parsed == ObservedLifecycle::Unknown {
        let reason = format!("unrecognized lifecycle status '{raw_str}' in '{path}'");
        unsupported.push((FieldCapability::LifecycleStatus, reason.clone()));
        Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)))
    } else {
        Some(ctx.field(FieldState::Known(parsed), Some(&excerpt), None))
    }
}

fn parse_lifecycle_str(raw: &str) -> ObservedLifecycle {
    match raw.to_ascii_lowercase().as_str() {
        "active" | "available" | "ga" | "generally_available" | "live" => ObservedLifecycle::Active,
        "deprecating" | "deprecation_scheduled" | "shutting_down" => ObservedLifecycle::Deprecating,
        "deprecated" | "legacy" => ObservedLifecycle::Deprecated,
        "retired" | "discontinued" | "sunset" | "eol" | "removed" => ObservedLifecycle::Retired,
        _ => ObservedLifecycle::Unknown,
    }
}

fn extract_aliases_field(
    item: &Value,
    field_path: Option<&str>,
    model_id: &str,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Vec<ObservedField<String>> {
    let Some(path) = field_path else {
        return Vec::new();
    };
    let Some(val) = resolve_json_path(item, path) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match val {
        Value::Array(arr) => {
            for entry in arr {
                if let Some(alias) = entry.as_str().map(str::trim).filter(|s| !s.is_empty())
                    && alias != model_id
                    && seen.insert(alias.to_string())
                {
                    out.push(ctx.field(FieldState::Known(alias.to_string()), Some(alias), None));
                }
            }
        }
        Value::String(s) => {
            let alias = s.trim();
            if !alias.is_empty() && alias != model_id {
                out.push(ctx.field(FieldState::Known(alias.to_string()), Some(alias), None));
            }
        }
        _ => {
            let reason = format!("aliases field '{path}' is neither string nor array");
            unsupported.push((FieldCapability::Alias, reason.clone()));
            out.push(ctx.field(FieldState::Unknown, Some(&value_excerpt(val)), Some(reason)));
        }
    }
    out
}

fn extract_string_array(val: &Value) -> Option<Vec<String>> {
    let arr = val.as_array()?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in arr {
        let s = entry.as_str()?.trim();
        if !s.is_empty() && seen.insert(s.to_ascii_lowercase()) {
            out.push(s.to_ascii_lowercase());
        }
    }
    Some(out)
}

fn extract_modalities_fields(
    item: &Value,
    config: &StructuredJsonListConfig,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Option<ObservedField<ObservedModalities>> {
    let explicit_in = config
        .input_modalities_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));
    let explicit_out = config
        .output_modalities_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));

    if explicit_in.is_some() || explicit_out.is_some() {
        let input = explicit_in
            .and_then(extract_string_array)
            .unwrap_or_default();
        let output = explicit_out
            .and_then(extract_string_array)
            .unwrap_or_default();
        let excerpt = format!(
            "in={} out={}",
            explicit_in.map(value_excerpt).unwrap_or_default(),
            explicit_out.map(value_excerpt).unwrap_or_default()
        );
        if input.is_empty() && output.is_empty() {
            let reason =
                "input/output modalities fields yielded no valid modality strings".to_string();
            unsupported.push((FieldCapability::Modalities, reason.clone()));
            return Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)));
        }
        return Some(ctx.field(
            FieldState::Known(ObservedModalities { input, output }),
            Some(&excerpt),
            None,
        ));
    }

    let path = config.modalities_field.as_deref()?;
    let val = resolve_json_path(item, path)?;
    let excerpt = value_excerpt(val);
    let Some(obj) = val.as_object() else {
        let reason = format!(
            "modalities field '{path}' is not an object with input/output arrays; undirected list rejected"
        );
        unsupported.push((FieldCapability::Modalities, reason.clone()));
        return Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)));
    };

    let input_val = obj.get("input").or_else(|| obj.get("input_modalities"));
    let output_val = obj.get("output").or_else(|| obj.get("output_modalities"));
    let input = input_val.and_then(extract_string_array).unwrap_or_default();
    let output = output_val
        .and_then(extract_string_array)
        .unwrap_or_default();
    if input.is_empty() && output.is_empty() {
        let reason = format!("modalities object '{path}' contained no valid input/output arrays");
        unsupported.push((FieldCapability::Modalities, reason.clone()));
        return Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)));
    }

    Some(ctx.field(
        FieldState::Known(ObservedModalities { input, output }),
        Some(&excerpt),
        None,
    ))
}

fn extract_capabilities_field(
    item: &Value,
    field_path: Option<&str>,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Vec<ObservedField<(String, bool)>> {
    let Some(path) = field_path else {
        return Vec::new();
    };
    let Some(val) = resolve_json_path(item, path) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let name = k.trim();
                if name.is_empty() {
                    continue;
                }
                if let Some(flag) = v.as_bool() {
                    let excerpt = format!("{name}={flag}");
                    out.push(ctx.field(
                        FieldState::Known((name.to_string(), flag)),
                        Some(&excerpt),
                        None,
                    ));
                }
            }
        }
        Value::Array(arr) => {
            for entry in arr {
                if let Some(name) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.push(ctx.field(
                        FieldState::Known((name.to_string(), true)),
                        Some(name),
                        None,
                    ));
                }
            }
        }
        _ => {
            let reason = format!("capabilities field '{path}' is neither object nor array");
            unsupported.push((FieldCapability::Capabilities, reason.clone()));
            out.push(ctx.field(FieldState::Unknown, Some(&value_excerpt(val)), Some(reason)));
        }
    }
    out
}

fn extract_parameters_field(
    item: &Value,
    field_path: Option<&str>,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Option<ObservedField<ObservedParameters>> {
    let path = field_path?;
    let val = resolve_json_path(item, path)?;
    let excerpt = value_excerpt(val);
    match val {
        Value::Object(obj) => {
            let supported = obj
                .get("supported")
                .and_then(extract_string_array)
                .unwrap_or_default();
            let rejected = obj
                .get("rejected")
                .and_then(extract_string_array)
                .unwrap_or_default();
            let deprecated_for_this_model = obj
                .get("deprecated_for_this_model")
                .or_else(|| obj.get("deprecated"))
                .and_then(extract_string_array)
                .unwrap_or_default();

            if supported.is_empty() && rejected.is_empty() && deprecated_for_this_model.is_empty() {
                let reason =
                    format!("parameters object '{path}' contained no recognized parameter lists");
                unsupported.push((FieldCapability::Parameters, reason.clone()));
                Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)))
            } else {
                Some(ctx.field(
                    FieldState::Known(ObservedParameters {
                        supported,
                        rejected,
                        deprecated_for_this_model,
                    }),
                    Some(&excerpt),
                    None,
                ))
            }
        }
        Value::Array(_) => {
            let supported = extract_string_array(val).unwrap_or_default();
            if supported.is_empty() {
                let reason =
                    format!("parameters array '{path}' contained no valid parameter names");
                unsupported.push((FieldCapability::Parameters, reason.clone()));
                Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)))
            } else {
                Some(ctx.field(
                    FieldState::Known(ObservedParameters {
                        supported,
                        rejected: Vec::new(),
                        deprecated_for_this_model: Vec::new(),
                    }),
                    Some(&excerpt),
                    None,
                ))
            }
        }
        _ => {
            let reason = format!("parameters field '{path}' is neither object nor array");
            unsupported.push((FieldCapability::Parameters, reason.clone()));
            Some(ctx.field(FieldState::Unknown, Some(&excerpt), Some(reason)))
        }
    }
}

fn extract_item_pricing(
    item: &Value,
    config: &StructuredJsonListConfig,
    ctx: &ExtractionContext<'_>,
    unsupported: &mut Vec<(FieldCapability, String)>,
) -> Vec<ObservedField<PricingDimensionObservation>> {
    let mut observations = Vec::new();
    let input_val = config
        .pricing_input_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));
    let output_val = config
        .pricing_output_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));

    if input_val.is_none() && output_val.is_none() {
        return observations;
    }

    let currency_val = config
        .pricing_currency_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));
    let unit_val = config
        .pricing_unit_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));
    let denom_val = config
        .pricing_scale_denominator_field
        .as_deref()
        .and_then(|p| resolve_json_path(item, p));

    if let Some(val) = input_val {
        let obs = build_pricing_field(
            val,
            BillingDirection::Input,
            currency_val,
            unit_val,
            denom_val,
            config,
            ctx,
        );
        if let Some(reason) = &obs.unsupported_reason {
            unsupported.push((FieldCapability::Pricing, reason.clone()));
        }
        observations.push(obs);
    }

    if let Some(val) = output_val {
        let obs = build_pricing_field(
            val,
            BillingDirection::Output,
            currency_val,
            unit_val,
            denom_val,
            config,
            ctx,
        );
        if let Some(reason) = &obs.unsupported_reason {
            unsupported.push((FieldCapability::Pricing, reason.clone()));
        }
        observations.push(obs);
    }

    observations
}

fn build_pricing_field(
    rate_val: &Value,
    direction: BillingDirection,
    currency_val: Option<&Value>,
    unit_val: Option<&Value>,
    denom_val: Option<&Value>,
    config: &StructuredJsonListConfig,
    ctx: &ExtractionContext<'_>,
) -> ObservedField<PricingDimensionObservation> {
    let raw_summary = format!(
        "rate={}, currency={}, unit={}, denom={}",
        value_excerpt(rate_val),
        currency_val
            .map(value_excerpt)
            .or_else(|| config.default_pricing_currency.clone())
            .unwrap_or_else(|| "none".to_string()),
        unit_val
            .map(value_excerpt)
            .or_else(|| config
                .default_pricing_unit
                .as_ref()
                .map(ToString::to_string))
            .unwrap_or_else(|| "none".to_string()),
        denom_val
            .map(value_excerpt)
            .or_else(|| config
                .default_pricing_scale_denominator
                .map(|d| d.to_string()))
            .unwrap_or_else(|| "none".to_string()),
    );

    let rate = match parse_positive_exact_decimal(rate_val) {
        Ok(rate) => rate,
        Err(reason) => {
            return ctx.field(FieldState::Unknown, Some(&raw_summary), Some(reason));
        }
    };

    let denomination =
        match resolve_denomination(currency_val, config.default_pricing_currency.as_deref()) {
            Ok(denom) => denom,
            Err(reason) => {
                return ctx.field(FieldState::Unknown, Some(&raw_summary), Some(reason));
            }
        };

    let scale = match resolve_billing_scale(
        unit_val,
        denom_val,
        config.default_pricing_unit.as_ref(),
        config.default_pricing_scale_denominator,
    ) {
        Ok(scale) => scale,
        Err(reason) => {
            return ctx.field(FieldState::Unknown, Some(&raw_summary), Some(reason));
        }
    };

    let (meter, default_modality) = meter_for_unit_and_direction(&scale.unit, direction);
    let modality = config.default_pricing_modality.unwrap_or(default_modality);

    let observation = PricingDimensionObservation {
        seller_id: ctx.provider_id.to_string(),
        seller_role: config.seller_role,
        route: None,
        operation: None,
        effective_from: None,
        effective_until: None,
        meter,
        direction,
        modality,
        state: ComponentState::KnownPrice,
        rate: Some(rate),
        denomination: Some(denomination),
        scale: Some(scale),
        qualifiers: BillingQualifiers::default(),
    };

    ctx.field(FieldState::Known(observation), Some(&raw_summary), None)
}

fn parse_positive_exact_decimal(val: &Value) -> std::result::Result<ExactDecimal, String> {
    let parsed = match val {
        Value::Number(num) => {
            let raw = num.to_string();
            if raw.starts_with('-') {
                return Err("negative pricing rate is invalid; treated as unknown".to_string());
            }
            ExactDecimal::parse(&raw)
                .map_err(|e| format!("pricing rate '{raw}' failed exact decimal parsing: {e}"))?
        }
        Value::String(s) => {
            let trimmed = s.trim();
            let lower = trimmed.to_ascii_lowercase();
            if trimmed.is_empty()
                || trimmed.starts_with('-')
                || lower == "nan"
                || lower == "inf"
                || lower == "+inf"
                || lower == "infinity"
                || lower == "+infinity"
            {
                return Err(format!(
                    "pricing rate '{trimmed}' is negative, NaN, or non-finite; treated as unknown"
                ));
            }
            ExactDecimal::parse(trimmed).map_err(|e| {
                format!("pricing rate '{trimmed}' failed exact decimal parsing: {e}")
            })?
        }
        Value::Null => return Err("pricing rate is null; treated as unknown".to_string()),
        _ => return Err("pricing rate must be a JSON number or decimal string".to_string()),
    };

    if parsed.is_zero() {
        return Err(
            "zero numeric pricing rate cannot establish a free tier without explicit pricing state"
                .to_string(),
        );
    }

    Ok(parsed)
}

fn resolve_denomination(
    payload_currency: Option<&Value>,
    default_currency: Option<&str>,
) -> std::result::Result<Denomination, String> {
    let raw = match payload_currency {
        Some(Value::String(s)) => s.trim(),
        Some(_) => {
            return Err("payload pricing currency is not a string; treated as unknown".to_string());
        }
        None => match default_currency.map(str::trim).filter(|s| !s.is_empty()) {
            Some(c) => c,
            None => {
                return Err(
                    "pricing currency is missing from both payload and config; treated as unknown"
                        .to_string(),
                );
            }
        },
    };

    if let Some(issuer) = raw.strip_prefix("credits:") {
        return Denomination::provider_credits(issuer.trim())
            .map_err(|e| format!("invalid provider credit issuer in '{raw}': {e}"));
    }

    Denomination::iso_currency(raw.to_ascii_uppercase())
        .map_err(|e| format!("invalid or ambiguous pricing currency '{raw}': {e}"))
}

fn resolve_billing_scale(
    payload_unit: Option<&Value>,
    payload_denom: Option<&Value>,
    default_unit: Option<&BillingUnitKind>,
    default_denom: Option<u64>,
) -> std::result::Result<BillingScale, String> {
    let (unit, implied_denom) = match payload_unit {
        Some(Value::String(s)) => parse_unit_string(s)?,
        Some(_) => {
            return Err("payload pricing unit is not a string; treated as unknown".to_string());
        }
        None => match default_unit {
            Some(u) => (u.clone(), None),
            None => {
                return Err(
                    "pricing unit is missing from both payload and config; treated as unknown"
                        .to_string(),
                );
            }
        },
    };

    let explicit_denom = match payload_denom {
        Some(val) => {
            let parsed = parse_positive_u64(val)
                .map_err(|r| format!("invalid payload pricing scale denominator: {r}"))?;
            Some(parsed)
        }
        None => default_denom,
    };

    let denominator = match (implied_denom, explicit_denom) {
        (Some(imp), Some(exp)) if imp != exp => {
            return Err(format!(
                "ambiguous pricing scale: unit implies denominator {imp}, but explicit denominator is {exp}"
            ));
        }
        (Some(imp), _) => imp,
        (None, Some(exp)) => exp,
        (None, None) => {
            return Err(format!(
                "pricing scale denominator is missing/ambiguous for unit '{unit}'"
            ));
        }
    };

    BillingScale::new(denominator, unit).map_err(|e| format!("invalid pricing billing scale: {e}"))
}

fn parse_unit_string(raw: &str) -> std::result::Result<(BillingUnitKind, Option<u64>), String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "per_million_tokens" | "per_1m_tokens" | "1m_tokens" | "million_tokens" => {
            Ok((BillingUnitKind::Tokens, Some(1_000_000)))
        }
        "per_thousand_tokens" | "per_1k_tokens" | "1k_tokens" => {
            Ok((BillingUnitKind::Tokens, Some(1_000)))
        }
        "per_token" => Ok((BillingUnitKind::Tokens, Some(1))),
        "tokens" => Ok((BillingUnitKind::Tokens, None)),
        "per_request" | "per_requests" => Ok((BillingUnitKind::Requests, Some(1))),
        "requests" => Ok((BillingUnitKind::Requests, None)),
        "per_image" | "per_images" => Ok((BillingUnitKind::Images, Some(1))),
        "images" => Ok((BillingUnitKind::Images, None)),
        "per_minute" | "per_audio_minute" => Ok((BillingUnitKind::AudioMinutes, Some(1))),
        "audio_minutes" => Ok((BillingUnitKind::AudioMinutes, None)),
        "per_second" | "per_audio_second" => Ok((BillingUnitKind::AudioSeconds, Some(1))),
        "audio_seconds" => Ok((BillingUnitKind::AudioSeconds, None)),
        "per_video_second" => Ok((BillingUnitKind::VideoSeconds, Some(1))),
        "video_seconds" => Ok((BillingUnitKind::VideoSeconds, None)),
        "per_video_minute" => Ok((BillingUnitKind::VideoMinutes, Some(1))),
        "video_minutes" => Ok((BillingUnitKind::VideoMinutes, None)),
        "per_million_chars" | "per_million_characters" => {
            Ok((BillingUnitKind::Characters, Some(1_000_000)))
        }
        "characters" => Ok((BillingUnitKind::Characters, None)),
        "per_page" => Ok((BillingUnitKind::Pages, Some(1))),
        "pages" => Ok((BillingUnitKind::Pages, None)),
        "per_document" => Ok((BillingUnitKind::Documents, Some(1))),
        "documents" => Ok((BillingUnitKind::Documents, None)),
        "per_typed_decision" | "per_decision" => Ok((BillingUnitKind::TypedDecisions, Some(1))),
        "typed_decisions" => Ok((BillingUnitKind::TypedDecisions, None)),
        "per_credit" => Ok((BillingUnitKind::Credits, Some(1))),
        "credits" => Ok((BillingUnitKind::Credits, None)),
        other => Err(format!("unrecognized or ambiguous pricing unit '{other}'")),
    }
}

fn meter_for_unit_and_direction(
    unit: &BillingUnitKind,
    direction: BillingDirection,
) -> (BillingMeter, PricingModality) {
    match unit {
        BillingUnitKind::Tokens => match direction {
            BillingDirection::Output => (BillingMeter::OutputTokens, PricingModality::Text),
            _ => (BillingMeter::InputTokens, PricingModality::Text),
        },
        BillingUnitKind::TokenHours => {
            (BillingMeter::CacheStorageTokenHours, PricingModality::Text)
        }
        BillingUnitKind::Requests => (BillingMeter::Requests, PricingModality::Generic),
        BillingUnitKind::SearchOperations => {
            (BillingMeter::SearchOperations, PricingModality::Generic)
        }
        BillingUnitKind::Images => (BillingMeter::Images, PricingModality::Image),
        BillingUnitKind::AudioSeconds => (BillingMeter::AudioSeconds, PricingModality::Audio),
        BillingUnitKind::AudioMinutes => (BillingMeter::AudioMinutes, PricingModality::Audio),
        BillingUnitKind::Characters => (BillingMeter::Characters, PricingModality::Text),
        BillingUnitKind::VideoSeconds | BillingUnitKind::VideoMinutes => {
            (BillingMeter::VideoSeconds, PricingModality::Video)
        }
        BillingUnitKind::Pages => (BillingMeter::Pages, PricingModality::Document),
        BillingUnitKind::Documents => (BillingMeter::Documents, PricingModality::Document),
        BillingUnitKind::Assets3d => (BillingMeter::Assets3d, PricingModality::ThreeD),
        BillingUnitKind::GenerationOperations3d => (
            BillingMeter::GenerationOperations3d,
            PricingModality::ThreeD,
        ),
        BillingUnitKind::TypedDecisions => {
            (BillingMeter::TypedDecisions, PricingModality::Decision)
        }
        BillingUnitKind::Credits => (BillingMeter::Credits, PricingModality::Generic),
        BillingUnitKind::Custom(name) => {
            (BillingMeter::Custom(name.clone()), PricingModality::Generic)
        }
    }
}

struct PaginationResult {
    follow_urls: Vec<String>,
    has_more_pages: bool,
}

fn extract_pagination_follow_urls(
    root: &Value,
    response: &SourceResponse<'_>,
    config: &StructuredJsonListConfig,
    warnings: &mut Vec<String>,
) -> PaginationResult {
    let next_page_url = config
        .next_page_url_pointer
        .as_deref()
        .and_then(|ptr| root.pointer(ptr))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let next_cursor = config
        .next_cursor_pointer
        .as_deref()
        .and_then(|ptr| root.pointer(ptr))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let has_more_flag = config
        .has_more_pointer
        .as_deref()
        .and_then(|ptr| root.pointer(ptr))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let has_more_pages = has_more_flag || next_page_url.is_some() || next_cursor.is_some();
    if !has_more_pages {
        return PaginationResult {
            follow_urls: Vec::new(),
            has_more_pages: false,
        };
    }

    let max_follow = effective_follow_limit(&response.source.follow_policy, config.max_follow_urls);
    if max_follow == 0 {
        if next_page_url.is_some() || next_cursor.is_some() {
            warnings.push(
                "pagination indicator present in payload, but follow_policy prevents following next-page links"
                    .to_string(),
            );
        }
        return PaginationResult {
            follow_urls: Vec::new(),
            has_more_pages: true,
        };
    }

    let base_url_str = effective_source_url(response);
    let Ok(base_url) = Url::parse(base_url_str) else {
        warnings.push(format!(
            "cannot resolve pagination follow URL because source URL '{base_url_str}' failed parsing"
        ));
        return PaginationResult {
            follow_urls: Vec::new(),
            has_more_pages: true,
        };
    };

    let mut candidate: Option<Url> = None;
    if let Some(raw_next) = next_page_url {
        match base_url.join(raw_next) {
            Ok(url) => candidate = Some(url),
            Err(err) => warnings.push(format!("ignored invalid next_page_url '{raw_next}': {err}")),
        }
    } else if let Some(cursor) = next_cursor {
        if let Some(param) = config
            .cursor_query_param
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut next_url = base_url.clone();
            let preserved: Vec<(String, String)> = next_url
                .query_pairs()
                .filter(|(k, _)| k != param)
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            {
                let mut pairs = next_url.query_pairs_mut();
                pairs.clear();
                for (k, v) in preserved {
                    pairs.append_pair(&k, &v);
                }
                pairs.append_pair(param, cursor);
            }
            candidate = Some(next_url);
        } else {
            warnings.push(
                "pagination next_cursor present in payload, but cursor_query_param is not configured"
                    .to_string(),
            );
        }
    }

    let mut follow_urls = Vec::new();
    if let Some(mut url) = candidate {
        url.set_fragment(None);
        let mut base_no_fragment = base_url.clone();
        base_no_fragment.set_fragment(None);
        let requested_no_fragment = Url::parse(response.requested_url).ok().map(|mut u| {
            u.set_fragment(None);
            u.to_string()
        });
        let final_no_fragment = Url::parse(response.final_url).ok().map(|mut u| {
            u.set_fragment(None);
            u.to_string()
        });
        let is_self_loop = url.as_str() == base_no_fragment.as_str()
            || requested_no_fragment
                .as_deref()
                .is_some_and(|r| r == url.as_str())
            || final_no_fragment
                .as_deref()
                .is_some_and(|f| f == url.as_str())
            || url.as_str() == response.final_url
            || url.as_str() == response.requested_url;
        if is_follow_url_permitted(&url, &base_url, response.source)
            && !is_self_loop
            && follow_urls.len() < max_follow
        {
            let url_str = url.to_string();
            if !follow_urls.contains(&url_str) {
                follow_urls.push(url_str);
            }
        } else if follow_urls.is_empty() {
            warnings.push(
                "pagination follow URL rejected by scheme, host allowlist, or self-loop guard"
                    .to_string(),
            );
        }
    }

    PaginationResult {
        follow_urls,
        has_more_pages: true,
    }
}

fn effective_follow_limit(policy: &FollowLinkPolicy, config_max: usize) -> usize {
    let config_cap = bounded_limit(config_max, DEFAULT_MAX_FOLLOW_URLS, HARD_MAX_FOLLOW_URLS);
    match policy {
        FollowLinkPolicy::None => 0,
        FollowLinkPolicy::PaginationNextLink { max_pages } => (*max_pages).min(config_cap),
        FollowLinkPolicy::SameOriginPathPrefix {
            max_follow_urls, ..
        } => (*max_follow_urls).min(config_cap),
    }
}

fn is_follow_url_permitted(candidate: &Url, base_url: &Url, source: &SourceDescriptor) -> bool {
    if !matches!(candidate.scheme(), "https" | "http") {
        return false;
    }
    if !candidate.username().is_empty() || candidate.password().is_some() {
        return false;
    }
    let Some(cand_host) = candidate
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
        .filter(|h| !h.is_empty())
    else {
        return false;
    };

    if source.allowed_hosts.is_empty() {
        let Some(base_host) = base_url
            .host_str()
            .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            .filter(|h| !h.is_empty())
        else {
            return false;
        };
        if cand_host != base_host {
            return false;
        }
    } else if !source.allowed_hosts.iter().any(|allowed| {
        allowed
            .trim()
            .trim_end_matches('.')
            .eq_ignore_ascii_case(&cand_host)
    }) {
        return false;
    }

    match &source.follow_policy {
        FollowLinkPolicy::None => return false,
        FollowLinkPolicy::PaginationNextLink { .. } => {
            if base_url.scheme() == "https" && candidate.scheme() == "http" {
                return false;
            }
        }
        FollowLinkPolicy::SameOriginPathPrefix { prefixes, .. } => {
            let same_origin = base_url.scheme() == candidate.scheme()
                && base_url
                    .host_str()
                    .is_some_and(|h| h.trim_end_matches('.').eq_ignore_ascii_case(&cand_host))
                && base_url.port_or_known_default() == candidate.port_or_known_default();
            if !same_origin {
                return false;
            }
            if !prefixes.is_empty() && !prefixes.iter().any(|p| candidate.path().starts_with(p)) {
                return false;
            }
        }
    }

    true
}

struct WalkBudget {
    max_depth: usize,
    max_nodes: usize,
    nodes_visited: usize,
    max_models: usize,
    depth_truncated: bool,
    node_truncated: bool,
    model_truncated: bool,
}

impl WalkBudget {
    fn visit_node(&mut self, depth: usize) -> bool {
        if depth > self.max_depth {
            self.depth_truncated = true;
            return false;
        }
        if self.nodes_visited >= self.max_nodes {
            self.node_truncated = true;
            return false;
        }
        self.nodes_visited += 1;
        true
    }

    fn should_stop(&self) -> bool {
        self.node_truncated || self.model_truncated
    }

    fn can_add_model(
        &mut self,
        current_count: usize,
        model_id: &str,
        existing: &BTreeMap<String, ModelObservationBundle>,
    ) -> bool {
        if existing.contains_key(model_id) {
            return true;
        }
        if current_count >= self.max_models {
            self.model_truncated = true;
            return false;
        }
        true
    }
}

fn schema_name_looks_like_model(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("model")
}

#[allow(clippy::too_many_arguments)]
fn extract_openapi_schema_node(
    root: &Value,
    schema: &Value,
    location: &str,
    endpoint_hint: Option<&str>,
    allow_direct_enum: bool,
    depth: usize,
    visited_refs: &mut Vec<String>,
    budget: &mut WalkBudget,
    config: &OpenApiExtractConfig,
    ctx: &ExtractionContext<'_>,
    models: &mut BTreeMap<String, ModelObservationBundle>,
    warnings: &mut Vec<String>,
) {
    if !budget.visit_node(depth) || budget.should_stop() {
        return;
    }

    let Some(obj) = schema.as_object() else {
        return;
    };

    if let Some(ref_str) = obj.get("$ref").and_then(Value::as_str) {
        if let Some(pointer) = ref_str.strip_prefix('#') {
            if visited_refs.iter().any(|r| r == ref_str) {
                return;
            }
            if let Some(target) = root.pointer(pointer) {
                visited_refs.push(ref_str.to_string());
                extract_openapi_schema_node(
                    root,
                    target,
                    location,
                    endpoint_hint,
                    allow_direct_enum,
                    depth + 1,
                    visited_refs,
                    budget,
                    config,
                    ctx,
                    models,
                    warnings,
                );
                visited_refs.pop();
            }
        } else if warnings.len() < MAX_SKIPPED_WARNINGS {
            warnings.push(format!(
                "skipped external OpenAPI $ref '{ref_str}' at '{location}'"
            ));
        }
        return;
    }

    if config.include_schema_x_model_id {
        if let Some(id) = obj
            .get("x-model-id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            record_openapi_model(id, Some(obj), location, endpoint_hint, budget, ctx, models);
        }
        if let Some(ids) = obj.get("x-model-ids").and_then(Value::as_array) {
            for entry in ids {
                if budget.model_truncated {
                    break;
                }
                if let Some(id) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    record_openapi_model(id, None, location, endpoint_hint, budget, ctx, models);
                }
            }
        }
    }

    if allow_direct_enum && config.include_enum_model_ids {
        if let Some(const_id) = obj
            .get("const")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            record_openapi_model(
                const_id,
                Some(obj),
                location,
                endpoint_hint,
                budget,
                ctx,
                models,
            );
        }
        if let Some(enum_vals) = obj.get("enum").and_then(Value::as_array) {
            for entry in enum_vals {
                if budget.model_truncated {
                    break;
                }
                if let Some(id) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let meta_obj = if enum_vals.len() == 1 {
                        Some(obj)
                    } else {
                        None
                    };
                    record_openapi_model(
                        id,
                        meta_obj,
                        location,
                        endpoint_hint,
                        budget,
                        ctx,
                        models,
                    );
                }
            }
        }
    }

    if allow_direct_enum
        && config.include_default_model_id
        && let Some(default_id) = obj
            .get("default")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "string")
    {
        record_openapi_model(
            default_id,
            None,
            location,
            endpoint_hint,
            budget,
            ctx,
            models,
        );
    }

    for combiner in ["oneOf", "anyOf", "allOf"] {
        if let Some(variants) = obj.get(combiner).and_then(Value::as_array) {
            for (idx, variant) in variants.iter().enumerate() {
                if budget.should_stop() {
                    break;
                }
                let sub_loc = format!("{location}.{combiner}[{idx}]");
                extract_openapi_schema_node(
                    root,
                    variant,
                    &sub_loc,
                    endpoint_hint,
                    allow_direct_enum,
                    depth + 1,
                    visited_refs,
                    budget,
                    config,
                    ctx,
                    models,
                    warnings,
                );
            }
        }
    }

    if let Some(items) = obj.get("items") {
        let sub_loc = format!("{location}.items");
        extract_openapi_schema_node(
            root,
            items,
            &sub_loc,
            endpoint_hint,
            allow_direct_enum,
            depth + 1,
            visited_refs,
            budget,
            config,
            ctx,
            models,
            warnings,
        );
    }

    if let Some(props) = obj.get("properties").and_then(Value::as_object) {
        for (prop_name, prop_schema) in props {
            if budget.should_stop() {
                break;
            }
            let is_model_prop = config.model_property_names.iter().any(|p| p == prop_name);
            let sub_loc = format!("{location}.properties.{prop_name}");
            extract_openapi_schema_node(
                root,
                prop_schema,
                &sub_loc,
                endpoint_hint,
                is_model_prop,
                depth + 1,
                visited_refs,
                budget,
                config,
                ctx,
                models,
                warnings,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_openapi_path_item(
    root: &Value,
    path_str: &str,
    path_item: &Value,
    visited_refs: &mut Vec<String>,
    budget: &mut WalkBudget,
    config: &OpenApiExtractConfig,
    ctx: &ExtractionContext<'_>,
    models: &mut BTreeMap<String, ModelObservationBundle>,
    warnings: &mut Vec<String>,
) {
    if !budget.visit_node(0) || budget.should_stop() {
        return;
    }
    let Some(path_obj) = path_item.as_object() else {
        return;
    };

    let endpoint_hint = if config.extract_endpoint_families {
        Some(path_str)
    } else {
        None
    };

    if config.include_schema_x_model_id
        && let Some(id) = path_obj
            .get("x-model-id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        record_openapi_model(
            id,
            Some(path_obj),
            &format!("paths.{path_str}"),
            endpoint_hint,
            budget,
            ctx,
            models,
        );
    }

    for method in ["get", "post", "put", "patch", "delete"] {
        let Some(op) = path_obj.get(method).and_then(Value::as_object) else {
            continue;
        };
        if budget.should_stop() {
            break;
        }
        let op_loc = format!("paths.{path_str}.{method}");
        let op_endpoint = op
            .get("x-endpoint-family")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(endpoint_hint);

        if config.include_schema_x_model_id {
            if let Some(id) = op
                .get("x-model-id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                record_openapi_model(id, Some(op), &op_loc, op_endpoint, budget, ctx, models);
            }
            if let Some(ids) = op.get("x-model-ids").and_then(Value::as_array) {
                for entry in ids {
                    if let Some(id) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        record_openapi_model(id, None, &op_loc, op_endpoint, budget, ctx, models);
                    }
                }
            }
        }

        if let Some(params) = op.get("parameters").and_then(Value::as_array) {
            for (idx, param) in params.iter().enumerate() {
                if budget.should_stop() {
                    break;
                }
                let Some(param_obj) = param.as_object() else {
                    continue;
                };
                let param_name = param_obj.get("name").and_then(Value::as_str).unwrap_or("");
                let is_model_param = config.model_property_names.iter().any(|p| p == param_name);
                if let Some(schema) = param_obj.get("schema") {
                    extract_openapi_schema_node(
                        root,
                        schema,
                        &format!("{op_loc}.parameters[{idx}]"),
                        op_endpoint,
                        is_model_param,
                        1,
                        visited_refs,
                        budget,
                        config,
                        ctx,
                        models,
                        warnings,
                    );
                }
            }
        }

        if let Some(content) = op
            .get("requestBody")
            .and_then(Value::as_object)
            .and_then(|rb| rb.get("content"))
            .and_then(Value::as_object)
        {
            for (media_type, media_obj) in content {
                if budget.should_stop() {
                    break;
                }
                if let Some(schema) = media_obj.as_object().and_then(|m| m.get("schema")) {
                    extract_openapi_schema_node(
                        root,
                        schema,
                        &format!("{op_loc}.requestBody.{media_type}"),
                        op_endpoint,
                        false,
                        1,
                        visited_refs,
                        budget,
                        config,
                        ctx,
                        models,
                        warnings,
                    );
                }
            }
        }

        if let Some(responses) = op.get("responses").and_then(Value::as_object) {
            for (status_key, resp_obj) in responses {
                if budget.should_stop() {
                    break;
                }
                if let Some(content) = resp_obj
                    .as_object()
                    .and_then(|r| r.get("content"))
                    .and_then(Value::as_object)
                {
                    for (media_type, media_obj) in content {
                        if budget.should_stop() {
                            break;
                        }
                        if let Some(schema) = media_obj.as_object().and_then(|m| m.get("schema")) {
                            extract_openapi_schema_node(
                                root,
                                schema,
                                &format!("{op_loc}.responses.{status_key}.{media_type}"),
                                op_endpoint,
                                false,
                                1,
                                visited_refs,
                                budget,
                                config,
                                ctx,
                                models,
                                warnings,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn record_openapi_model(
    model_id: &str,
    meta_obj: Option<&serde_json::Map<String, Value>>,
    location: &str,
    endpoint_hint: Option<&str>,
    budget: &mut WalkBudget,
    ctx: &ExtractionContext<'_>,
    models: &mut BTreeMap<String, ModelObservationBundle>,
) {
    let count = models.len();
    if !budget.can_add_model(count, model_id, models) {
        return;
    }

    let bundle = models
        .entry(model_id.to_string())
        .or_insert_with(|| ctx.empty_bundle(model_id.to_string()));

    let base_excerpt = format!("openapi {location} model_id={model_id}");

    if let Some(obj) = meta_obj {
        if bundle.display_name.is_none()
            && let Some(title) = obj
                .get("x-display-name")
                .or_else(|| obj.get("title"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let ex = format!("{base_excerpt} title={title}");
            bundle.display_name =
                Some(ctx.field(FieldState::Known(title.to_string()), Some(&ex), None));
        }

        if bundle.model_family.is_none()
            && let Some(family) = obj
                .get("x-model-family")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let ex = format!("{base_excerpt} x-model-family={family}");
            bundle.model_family =
                Some(ctx.field(FieldState::Known(family.to_string()), Some(&ex), None));
        }

        if bundle.context_window.is_none()
            && let Some(cw_val) = obj.get("x-context-window")
            && let Ok(cw) = parse_positive_u64(cw_val)
        {
            let ex = format!("{base_excerpt} x-context-window={cw}");
            bundle.context_window = Some(ctx.field(FieldState::Known(cw), Some(&ex), None));
        }

        if bundle.max_output_tokens.is_none()
            && let Some(out_val) = obj.get("x-max-output-tokens")
            && let Ok(out_tokens) = parse_positive_u64(out_val)
        {
            let ex = format!("{base_excerpt} x-max-output-tokens={out_tokens}");
            bundle.max_output_tokens =
                Some(ctx.field(FieldState::Known(out_tokens), Some(&ex), None));
        }

        if bundle.lifecycle_status.is_none() {
            if obj.get("deprecated").and_then(Value::as_bool) == Some(true) {
                let ex = format!("{base_excerpt} deprecated=true");
                bundle.lifecycle_status = Some(ctx.field(
                    FieldState::Known(ObservedLifecycle::Deprecated),
                    Some(&ex),
                    None,
                ));
            } else if let Some(raw_lc) = obj
                .get("x-lifecycle")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let parsed = parse_lifecycle_str(raw_lc);
                if parsed != ObservedLifecycle::Unknown {
                    let ex = format!("{base_excerpt} x-lifecycle={raw_lc}");
                    bundle.lifecycle_status =
                        Some(ctx.field(FieldState::Known(parsed), Some(&ex), None));
                }
            }
        }

        if bundle.aliases.is_empty()
            && let Some(aliases) = obj.get("x-aliases").and_then(extract_string_array)
        {
            for alias in aliases {
                if alias != model_id {
                    let ex = format!("{base_excerpt} x-alias={alias}");
                    bundle
                        .aliases
                        .push(ctx.field(FieldState::Known(alias), Some(&ex), None));
                }
            }
        }

        if bundle.endpoint_family.is_none()
            && let Some(ef) = obj
                .get("x-endpoint-family")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let ex = format!("{base_excerpt} x-endpoint-family={ef}");
            bundle.endpoint_family =
                Some(ctx.field(FieldState::Known(ef.to_string()), Some(&ex), None));
        }
    }

    if bundle.endpoint_family.is_none()
        && let Some(endpoint) = endpoint_hint.map(str::trim).filter(|s| !s.is_empty())
    {
        let ex = format!("{base_excerpt} path={endpoint}");
        bundle.endpoint_family = Some(ctx.field_with_confidence(
            FieldState::Known(endpoint.to_string()),
            Some(&ex),
            None,
            ctx.confidence,
        ));
    }
}

fn finalize_unsupported_fields(bundle: &mut ModelObservationBundle) {
    let checks: &[(FieldCapability, bool, &str)] = &[
        (
            FieldCapability::DisplayName,
            bundle.display_name.is_some(),
            "display_name not present or configured in structured source",
        ),
        (
            FieldCapability::ModelFamily,
            bundle.model_family.is_some(),
            "model_family not present or configured in structured source",
        ),
        (
            FieldCapability::Alias,
            !bundle.aliases.is_empty(),
            "aliases not present or configured in structured source",
        ),
        (
            FieldCapability::Replacement,
            bundle.replacement.is_some(),
            "replacement not present or configured in structured source",
        ),
        (
            FieldCapability::ContextWindow,
            bundle.context_window.is_some(),
            "context_window not present or configured in structured source",
        ),
        (
            FieldCapability::MaxOutputTokens,
            bundle.max_output_tokens.is_some(),
            "max_output_tokens not present or configured in structured source",
        ),
        (
            FieldCapability::LifecycleStatus,
            bundle.lifecycle_status.is_some(),
            "lifecycle_status not present or configured in structured source",
        ),
        (
            FieldCapability::ReleaseDate,
            bundle.release_date.is_some(),
            "release_date not present or configured in structured source",
        ),
        (
            FieldCapability::DeprecationDate,
            bundle.deprecation_date.is_some(),
            "deprecation_date not present or configured in structured source",
        ),
        (
            FieldCapability::SunsetDate,
            bundle.sunset_date.is_some(),
            "sunset_date not present or configured in structured source",
        ),
        (
            FieldCapability::Modalities,
            bundle.modalities.is_some(),
            "modalities not present or configured in structured source",
        ),
        (
            FieldCapability::Capabilities,
            !bundle.capabilities.is_empty(),
            "capabilities not present or configured in structured source",
        ),
        (
            FieldCapability::Parameters,
            bundle.parameters.is_some(),
            "parameters not present or configured in structured source",
        ),
        (
            FieldCapability::EndpointFamily,
            bundle.endpoint_family.is_some(),
            "endpoint_family not present or configured in structured source",
        ),
        (
            FieldCapability::SupportedEndpointFamilies,
            bundle.supported_endpoint_families.is_some(),
            "supported_endpoint_families not present or configured in structured source",
        ),
        (
            FieldCapability::DecisionApi,
            bundle.decision_api.is_some(),
            "decision_api not present or configured in structured source",
        ),
        (
            FieldCapability::Pricing,
            !bundle.pricing_dimensions.is_empty(),
            "pricing not present or configured with explicit currency/unit/scale",
        ),
    ];

    for (cap, is_populated, reason) in checks {
        if !is_populated
            && !bundle
                .unsupported_fields
                .iter()
                .any(|(existing, _)| existing == cap)
        {
            bundle
                .unsupported_fields
                .push((*cap, (*reason).to_string()));
        }
    }
}

fn undeclared_source_capabilities(
    declared: &[FieldCapability],
    supported: &BTreeSet<FieldCapability>,
) -> Vec<(FieldCapability, String)> {
    declared
        .iter()
        .copied()
        .filter(|cap| !supported.contains(cap))
        .map(|cap| {
            (
                cap,
                format!("declared source capability '{cap}' is not configured for this extractor"),
            )
        })
        .collect()
}

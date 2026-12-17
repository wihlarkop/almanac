use crate::model::ScrapedModel;
use crate::observation::{
    Confidence, FieldState, ModelObservationBundle, ObservedDecisionApi, ObservedField,
    ObservedLifecycle, PricingDimensionObservation,
};
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingMode, BillingScale, BillingUnitKind, ChargeComponent,
    ComponentState, Denomination, PricingModality, SellerRole, TokenModality,
};
use crate::sources::FieldCapability;
use crate::staging_fs::{self, StagingRoot};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const EMBEDDED_MODEL_SCHEMA: &str = include_str!("../../schema/model.schema.json");

static MODEL_SCHEMA_VALIDATOR: OnceLock<std::result::Result<jsonschema::Validator, String>> =
    OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedCandidateWrite {
    pub relative_path: PathBuf,
    pub yaml_content: String,
    pub sha256: String,
    pub byte_len: u64,
    pub provider: String,
    pub model_id: String,
}

pub fn generate_yaml(model: &ScrapedModel, _today: &str) -> String {
    let context_window = model.context_window.filter(|value| *value > 0);
    let max_output_tokens = model.max_output_tokens.filter(|value| *value > 0);
    // A scrape date is a retrieval date, not an independent verification date.
    // Keep observations that exist, while marking every omitted fact unknown.
    let document = json!({
        "id": model.id,
        "provider": model.provider,
        "display_name": model.display_name.as_deref().unwrap_or(&model.id),
        "status": "unknown",
        "release_date": null,
        "deprecation_date": null,
        "sunset_date": null,
        "replacement": null,
        "context_window": context_window,
        "context_window_state": if context_window.is_some() { "known" } else { "unknown" },
        "max_output_tokens": max_output_tokens,
        "max_output_tokens_state": if max_output_tokens.is_some() { "known" } else { "unknown" },
        "modalities": null,
        "modalities_state": "unknown",
        "capabilities": {},
        "capabilities_state": "unknown",
        "parameters": { "supported": [], "rejected": [], "deprecated_for_this_model": [] },
        "parameters_state": "unknown",
        "pricing": null,
        // ScrapedModel has no typed unit/currency/provenance, so even observed
        // numeric candidates are not safe to publish as pricing yet.
        "pricing_state": "unknown",
        "last_verified": null,
        "confidence": "unknown",
        "endpoint_family": "unknown",
        "sources": [{ "url": model.source_url }]
    });

    serde_saphyr::to_string(&document).expect("serializing a JSON value to YAML cannot fail")
}

pub fn write_model(
    model: &ScrapedModel,
    models_root: &Path,
    today: &str,
) -> Result<std::path::PathBuf> {
    staging_fs::validate_catalog_identifier(&model.provider)
        .context("invalid provider path component")?;
    staging_fs::validate_catalog_identifier(&model.id)
        .context("invalid model id path component")?;
    ensure!(
        !models_root.as_os_str().is_empty(),
        "models_root must not be empty"
    );

    let rel_path = Path::new(&model.provider).join(format!("{}.yaml", model.id));
    staging_fs::reject_symlinks_and_reparse_points(models_root, &rel_path)?;

    match std::fs::symlink_metadata(models_root) {
        Ok(meta) => ensure!(
            meta.file_type().is_dir(),
            "models_root {} is not a directory",
            models_root.display()
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err)
                .with_context(|| format!("inspecting models_root {}", models_root.display()));
        }
    }

    let dir = models_root.join(&model.provider);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("creating provider directory {}", dir.display()))?;
    staging_fs::reject_symlinks_and_reparse_points(models_root, &rel_path)?;

    let dir_meta = std::fs::symlink_metadata(&dir)
        .with_context(|| format!("inspecting provider directory {}", dir.display()))?;
    ensure!(
        dir_meta.file_type().is_dir(),
        "provider path {} is not a directory",
        dir.display()
    );

    let path = dir.join(format!("{}.yaml", model.id));
    match std::fs::symlink_metadata(&path) {
        Ok(_) => bail!("file already exists, skipping: {}", path.display()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("inspecting target path {}", path.display()));
        }
    }

    let yaml = generate_yaml(model, today);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("exclusively creating model file {}", path.display()))?;

    let write_result = file
        .write_all(yaml.as_bytes())
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing model file {}", path.display()));

    if let Err(err) = write_result {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(err);
    }

    Ok(path)
}

/// Generates schema-valid candidate YAML from a typed `ModelObservationBundle`.
///
/// Fails closed on unknown/incomplete fields and never maps absence or zero rates
/// to `free`, never sets `last_verified` from retrieval timestamps, and never sets
/// `confidence` to `"official"` unless strictly derived from non-scrape verified
/// catalog state in `catalog_root_existing`.
pub fn generate_candidate_yaml_from_bundle(
    bundle: &ModelObservationBundle,
    catalog_root_existing: Option<&serde_json::Value>,
) -> Result<String> {
    staging_fs::validate_catalog_identifier(&bundle.provider)
        .context("invalid bundle provider identifier")?;
    staging_fs::validate_catalog_identifier(&bundle.model_id)
        .context("invalid bundle model_id identifier")?;

    let source_url = bundle.source_url.trim();
    ensure!(
        is_http_url(source_url),
        "bundle.source_url '{source_url}' must be a valid http(s) URL"
    );

    let display_name = bundle
        .display_name
        .as_ref()
        .and_then(|field| match &field.state {
            FieldState::Known(value) => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            FieldState::Unknown | FieldState::NotApplicable => None,
        })
        .unwrap_or_else(|| bundle.model_id.clone());

    let status = match bundle.lifecycle_status.as_ref().map(|field| &field.state) {
        Some(FieldState::Known(ObservedLifecycle::Active)) => "active",
        Some(FieldState::Known(ObservedLifecycle::Deprecating)) => "deprecating",
        Some(FieldState::Known(ObservedLifecycle::Deprecated)) => "deprecated",
        Some(FieldState::Known(ObservedLifecycle::Retired)) => "retired",
        Some(FieldState::Known(ObservedLifecycle::Unknown))
        | Some(FieldState::Unknown)
        | Some(FieldState::NotApplicable)
        | None => "unknown",
    };

    let release_date = optional_valid_date(&bundle.release_date);
    let deprecation_date = optional_valid_date(&bundle.deprecation_date);
    let sunset_date = optional_valid_date(&bundle.sunset_date);
    let (release_date, deprecation_date, sunset_date) =
        enforce_date_order(release_date, deprecation_date, sunset_date);

    let replacement = bundle
        .replacement
        .as_ref()
        .and_then(|field| match &field.state {
            FieldState::Known(value) => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            FieldState::Unknown | FieldState::NotApplicable => None,
        });

    let (context_window, context_window_state) = positive_limit_field(&bundle.context_window);
    let (max_output_tokens, max_output_tokens_state) =
        positive_limit_field(&bundle.max_output_tokens);

    let (modalities, modalities_state) = resolve_modalities(&bundle.modalities);
    let (capabilities, capabilities_state) = resolve_capabilities(&bundle.capabilities);
    let (parameters, parameters_state) = resolve_parameters(&bundle.parameters);
    let mut endpoint_family = resolve_endpoint_family(&bundle.endpoint_family);
    let mut supported_endpoint_families =
        resolve_supported_endpoint_families(&bundle.supported_endpoint_families);
    let mut decision_api = resolve_decision_api(&bundle.decision_api);
    let has_verified_native_decision = decision_api
        .as_ref()
        .and_then(|v| v.get("native").and_then(serde_json::Value::as_bool))
        == Some(true);

    // Fail closed: never emit 'decisions' without verified decision_api.native == true,
    // and never emit orphaned native decision_api without a verified 'decisions' endpoint.
    if !has_verified_native_decision {
        if endpoint_family == "decisions" {
            endpoint_family = "unknown";
        }
        supported_endpoint_families.retain(|ef| *ef != "decisions");
    } else if endpoint_family != "decisions" && !supported_endpoint_families.contains(&"decisions")
    {
        decision_api = None;
    }

    let (last_verified, confidence) = derive_candidate_confidence(bundle, catalog_root_existing)?;

    let pricing_projection =
        project_pricing_dimensions(&bundle.pricing_dimensions, &bundle.unsupported_fields);

    let mut root = serde_json::Map::new();
    root.insert("id".to_string(), json!(bundle.model_id));
    root.insert("provider".to_string(), json!(bundle.provider));
    root.insert("display_name".to_string(), json!(display_name));
    root.insert("status".to_string(), json!(status));
    root.insert("release_date".to_string(), json!(release_date));
    root.insert("deprecation_date".to_string(), json!(deprecation_date));
    root.insert("sunset_date".to_string(), json!(sunset_date));
    root.insert("replacement".to_string(), json!(replacement));
    root.insert("context_window".to_string(), json!(context_window));
    root.insert(
        "context_window_state".to_string(),
        json!(context_window_state),
    );
    root.insert("max_output_tokens".to_string(), json!(max_output_tokens));
    root.insert(
        "max_output_tokens_state".to_string(),
        json!(max_output_tokens_state),
    );
    root.insert("modalities".to_string(), modalities);
    root.insert("modalities_state".to_string(), json!(modalities_state));
    root.insert("capabilities".to_string(), capabilities);
    root.insert("capabilities_state".to_string(), json!(capabilities_state));
    root.insert("parameters".to_string(), parameters);
    root.insert("parameters_state".to_string(), json!(parameters_state));

    match pricing_projection {
        PricingProjection::Published { offers } => {
            root.insert("pricing".to_string(), serde_json::Value::Null);
            root.insert("pricing_state".to_string(), json!("published"));
            root.insert(
                "pricing_offers".to_string(),
                serde_json::Value::Array(offers),
            );
        }
        PricingProjection::Free { offers } => {
            // Schema forbids `"pricing": null` when `pricing_state == "free"`.
            root.insert("pricing_state".to_string(), json!("free"));
            root.insert(
                "pricing_offers".to_string(),
                serde_json::Value::Array(offers),
            );
        }
        PricingProjection::UnverifiedWithOffers { offers } => {
            root.insert("pricing".to_string(), serde_json::Value::Null);
            root.insert("pricing_state".to_string(), json!("unknown"));
            root.insert(
                "pricing_offers".to_string(),
                serde_json::Value::Array(offers),
            );
        }
        PricingProjection::Unknown => {
            root.insert("pricing".to_string(), serde_json::Value::Null);
            root.insert("pricing_state".to_string(), json!("unknown"));
        }
    }

    root.insert("last_verified".to_string(), json!(last_verified));
    root.insert("confidence".to_string(), json!(confidence));
    root.insert("endpoint_family".to_string(), json!(endpoint_family));
    if !supported_endpoint_families.is_empty() {
        root.insert(
            "supported_endpoint_families".to_string(),
            json!(supported_endpoint_families),
        );
    }
    if let Some(decision_obj) = decision_api {
        root.insert("decision_api".to_string(), decision_obj);
    }
    root.insert("sources".to_string(), json!([{ "url": source_url }]));

    let document = serde_json::Value::Object(root);
    validate_against_model_schema(&document)?;

    serde_saphyr::to_string(&document).context("serializing candidate model to YAML")
}

/// Validates and stages a new candidate model YAML file inside an isolated `StagingRoot`.
///
/// Refuses to stage if `models/<provider>/<model_id>.yaml` (or `<provider>/<model_id>.yaml`)
/// already exists in `trusted_models_dir`, never modifies `trusted_models_dir`, writes
/// exclusively without clobbering inside `staging_root`, and returns the SHA-256 digest and
/// byte length of the written file.
pub fn stage_candidate_bundle(
    staging_root: &mut StagingRoot,
    bundle: &ModelObservationBundle,
    trusted_models_dir: &Path,
) -> Result<StagedCandidateWrite> {
    ensure!(
        !trusted_models_dir.as_os_str().is_empty(),
        "trusted_models_dir must not be empty"
    );

    let relative_path =
        staging_fs::validate_relative_candidate_path(&bundle.provider, &bundle.model_id)?;
    let rel_inside_models = Path::new(&bundle.provider).join(format!("{}.yaml", bundle.model_id));

    staging_fs::reject_symlinks_and_reparse_points(trusted_models_dir, &relative_path)?;
    staging_fs::reject_symlinks_and_reparse_points(trusted_models_dir, &rel_inside_models)?;

    for candidate_existing in [
        trusted_models_dir.join(&relative_path),
        trusted_models_dir.join(&rel_inside_models),
    ] {
        match std::fs::symlink_metadata(&candidate_existing) {
            Ok(_) => bail!(
                "refusing to stage existing trusted catalog model (changes require review proposal): {}",
                candidate_existing.display()
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| {
                    format!(
                        "inspecting trusted model path {}",
                        candidate_existing.display()
                    )
                });
            }
        }
    }

    let yaml_content = generate_candidate_yaml_from_bundle(bundle, None)?;
    let bytes = yaml_content.as_bytes();
    let sha256 = staging_fs::sha256_hex(bytes);
    let byte_len = bytes.len() as u64;

    staging_fs::write_exclusive_new(staging_root, &relative_path, bytes)
        .context("staging candidate model YAML inside isolated staging root")?;

    Ok(StagedCandidateWrite {
        relative_path,
        yaml_content,
        sha256,
        byte_len,
        provider: bundle.provider.clone(),
        model_id: bundle.model_id.clone(),
    })
}

enum PricingProjection {
    Published { offers: Vec<serde_json::Value> },
    Free { offers: Vec<serde_json::Value> },
    UnverifiedWithOffers { offers: Vec<serde_json::Value> },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct OfferGroupKey {
    seller_id: String,
    seller_role: SellerRole,
    route: Option<String>,
    operation: Option<String>,
    region: Option<String>,
    tier_name: Option<String>,
    billing_mode: Option<BillingMode>,
    effective_from: Option<String>,
    effective_until: Option<String>,
}

struct ProjectedComponent {
    json: serde_json::Value,
    state: ComponentState,
    billing_direction: BillingDirection,
    is_token_meter: bool,
    has_credit_issuer: bool,
    meter: String,
    direction: String,
    modality: String,
    qualifiers: BTreeMap<String, String>,
    prompt_min_tokens: Option<u64>,
    prompt_max_tokens: Option<u64>,
}

fn project_pricing_dimensions(
    dimensions: &[ObservedField<PricingDimensionObservation>],
    unsupported_fields: &[(FieldCapability, String)],
) -> PricingProjection {
    if dimensions.is_empty() {
        return PricingProjection::Unknown;
    }

    let mut groups: BTreeMap<OfferGroupKey, Vec<ProjectedComponent>> = BTreeMap::new();
    let mut has_published = false;
    let mut has_free = false;
    let mut saw_unknown_or_incomplete = unsupported_fields
        .iter()
        .any(|(capability, _)| *capability == FieldCapability::Pricing);

    for field in dimensions {
        let obs = match &field.state {
            FieldState::Known(obs) => obs,
            FieldState::Unknown => {
                saw_unknown_or_incomplete = true;
                continue;
            }
            FieldState::NotApplicable => continue,
        };

        let Ok(projected) = project_single_dimension(field, obs) else {
            saw_unknown_or_incomplete = true;
            continue;
        };

        match projected.1.state {
            ComponentState::KnownPrice => has_published = true,
            ComponentState::KnownFree => has_free = true,
            ComponentState::Unknown | ComponentState::NotPubliclyPriced => {
                saw_unknown_or_incomplete = true;
            }
            ComponentState::NotApplicable => {}
        }

        groups.entry(projected.0).or_default().push(projected.1);
    }

    if groups.is_empty() {
        return PricingProjection::Unknown;
    }

    let mut all_offers_verified_free = true;
    let mut offers = Vec::with_capacity(groups.len());
    for (key, components) in groups {
        if components.is_empty() || has_overlapping_prompt_tiers(&components) {
            return PricingProjection::Unknown;
        }
        if !offer_is_verified_free(&key, &components) {
            all_offers_verified_free = false;
        }

        let mut offer_obj = serde_json::Map::new();
        offer_obj.insert("seller_id".to_string(), json!(key.seller_id));
        offer_obj.insert(
            "seller_role".to_string(),
            json!(seller_role_str(key.seller_role)),
        );
        if let Some(route) = key.route {
            offer_obj.insert("route".to_string(), json!(route));
        }
        if let Some(operation) = key.operation {
            offer_obj.insert("operation".to_string(), json!(operation));
        }
        if let Some(region) = key.region {
            offer_obj.insert("region".to_string(), json!(region));
        }
        if let Some(tier_name) = key.tier_name {
            offer_obj.insert("tier_name".to_string(), json!(tier_name));
        }
        if let Some(billing_mode) = key.billing_mode {
            offer_obj.insert(
                "billing_mode".to_string(),
                json!(billing_mode_str(billing_mode)),
            );
        }
        if let Some(effective_from) = key.effective_from {
            offer_obj.insert("effective_from".to_string(), json!(effective_from));
        }
        if let Some(effective_until) = key.effective_until {
            offer_obj.insert("effective_until".to_string(), json!(effective_until));
        }

        let comp_values: Vec<serde_json::Value> = components.into_iter().map(|c| c.json).collect();
        offer_obj.insert(
            "components".to_string(),
            serde_json::Value::Array(comp_values),
        );
        offers.push(serde_json::Value::Object(offer_obj));
    }

    if offers.is_empty() {
        PricingProjection::Unknown
    } else if has_published {
        PricingProjection::Published { offers }
    } else if has_free && !saw_unknown_or_incomplete && all_offers_verified_free {
        PricingProjection::Free { offers }
    } else {
        PricingProjection::UnverifiedWithOffers { offers }
    }
}

fn is_primary_usage_direction(direction: BillingDirection) -> bool {
    matches!(
        direction,
        BillingDirection::Input
            | BillingDirection::Output
            | BillingDirection::Operation
            | BillingDirection::Request
            | BillingDirection::Credit
    )
}

fn is_token_meter(meter: &BillingMeter) -> bool {
    matches!(
        meter,
        BillingMeter::InputTokens
            | BillingMeter::OutputTokens
            | BillingMeter::CachedInputTokens
            | BillingMeter::CachedOutputTokens
            | BillingMeter::CacheWriteTokens
            | BillingMeter::BatchInputTokens
            | BillingMeter::BatchOutputTokens
            | BillingMeter::ReasoningTokens
            | BillingMeter::MultimodalInputTokens(_)
            | BillingMeter::MultimodalOutputTokens(_)
    )
}

fn offer_has_commercial_scope_restrictions(key: &OfferGroupKey) -> bool {
    key.route.is_some()
        || key.operation.is_some()
        || key.region.is_some()
        || key.tier_name.is_some()
        || !matches!(key.billing_mode, None | Some(BillingMode::Sync))
        || key.seller_role == SellerRole::ThirdPartyHost
        || key.effective_from.is_some()
        || key.effective_until.is_some()
}

fn component_is_unconditional_free(component: &ProjectedComponent) -> bool {
    component.prompt_min_tokens.is_none()
        && component.prompt_max_tokens.is_none()
        && component.qualifiers.is_empty()
        && !component.has_credit_issuer
        && component.json.get("credit_issuer").is_none()
}

fn offer_is_verified_free(key: &OfferGroupKey, components: &[ProjectedComponent]) -> bool {
    if !components
        .iter()
        .any(|c| c.state == ComponentState::KnownFree)
    {
        return true;
    }

    if offer_has_commercial_scope_restrictions(key) {
        return false;
    }

    if components
        .iter()
        .filter(|c| c.state == ComponentState::KnownFree)
        .any(|c| !component_is_unconditional_free(c))
    {
        return false;
    }

    let has_primary_free = components.iter().any(|c| {
        c.state == ComponentState::KnownFree && is_primary_usage_direction(c.billing_direction)
    });
    if !has_primary_free {
        return false;
    }

    let has_token_input_free = components.iter().any(|c| {
        c.is_token_meter
            && c.billing_direction == BillingDirection::Input
            && c.state == ComponentState::KnownFree
    });
    let has_token_input_na = components.iter().any(|c| {
        c.is_token_meter
            && c.billing_direction == BillingDirection::Input
            && c.state == ComponentState::NotApplicable
    });
    let has_token_output_free = components.iter().any(|c| {
        c.is_token_meter
            && c.billing_direction == BillingDirection::Output
            && c.state == ComponentState::KnownFree
    });
    let has_token_output_na = components.iter().any(|c| {
        c.is_token_meter
            && c.billing_direction == BillingDirection::Output
            && c.state == ComponentState::NotApplicable
    });

    if has_token_input_free && !(has_token_output_free || has_token_output_na) {
        return false;
    }
    if has_token_output_free && !(has_token_input_free || has_token_input_na) {
        return false;
    }

    true
}

fn project_single_dimension(
    field: &ObservedField<PricingDimensionObservation>,
    obs: &PricingDimensionObservation,
) -> Result<(OfferGroupKey, ProjectedComponent)> {
    let seller_id = obs.seller_id.trim();
    ensure!(!seller_id.is_empty(), "empty seller_id");
    let seller_role = obs
        .seller_role
        .context("missing seller_role for pricing_offers schema")?;
    let scale = match (&obs.scale, obs.state) {
        (Some(scale), _) => scale.clone(),
        (None, ComponentState::KnownPrice) => {
            bail!("missing scale for pricing_offers schema")
        }
        (
            None,
            ComponentState::KnownFree
            | ComponentState::Unknown
            | ComponentState::NotPubliclyPriced
            | ComponentState::NotApplicable,
        ) => BillingScale::per_one(default_unit_for_meter(&obs.meter)?),
    };

    if obs.qualifiers.prompt_max_tokens == Some(0) {
        bail!("prompt_max_tokens must be >= 1");
    }

    let source_url = field.source_url.trim();
    if !source_url.is_empty() && !is_http_url(source_url) {
        bail!("invalid component source_url");
    }

    let component = ChargeComponent {
        meter: obs.meter.clone(),
        direction: obs.direction,
        modality: obs.modality,
        state: obs.state,
        rate: obs.rate,
        denomination: obs.denomination.clone(),
        scale: Some(scale.clone()),
        qualifiers: obs.qualifiers.clone(),
        included_allowance: None,
        additive: true,
        reason: field.unsupported_reason.clone(),
    };
    component.validate()?;

    let meter = billing_meter_string(&obs.meter)?;
    let direction = serialize_snake_enum(&obs.direction)?;
    let modality = pricing_modality_str(obs.modality).to_string();
    let unit = scale.unit.to_string();
    ensure!(!unit.trim().is_empty(), "empty billing scale unit");

    let mut comp_obj = serde_json::Map::new();
    comp_obj.insert("meter".to_string(), json!(meter));
    comp_obj.insert("direction".to_string(), json!(direction));
    comp_obj.insert("modality".to_string(), json!(modality));
    comp_obj.insert("state".to_string(), json!(component_state_str(obs.state)));

    if obs.state == ComponentState::KnownPrice {
        let rate = obs.rate.context("known_price requires rate")?;
        comp_obj.insert("rate".to_string(), json!(rate.to_canonical_string()));
        match obs
            .denomination
            .as_ref()
            .context("known_price requires denomination")?
        {
            Denomination::IsoCurrency(code) => {
                comp_obj.insert("currency".to_string(), json!(code));
            }
            Denomination::ProviderCredits { issuer } => {
                comp_obj.insert("credit_issuer".to_string(), json!(issuer.trim()));
            }
        }
    }

    comp_obj.insert("denominator".to_string(), json!(scale.denominator));
    comp_obj.insert("unit".to_string(), json!(unit));

    if let Some(min_tokens) = obs.qualifiers.prompt_min_tokens {
        comp_obj.insert("prompt_min_tokens".to_string(), json!(min_tokens));
    }
    if let Some(max_tokens) = obs.qualifiers.prompt_max_tokens {
        comp_obj.insert("prompt_max_tokens".to_string(), json!(max_tokens));
    }

    let qualifiers_map = build_component_qualifiers_map(&obs.qualifiers);
    if !qualifiers_map.is_empty() {
        let mut qual_obj = serde_json::Map::new();
        for (k, v) in &qualifiers_map {
            qual_obj.insert(k.clone(), json!(v));
        }
        comp_obj.insert(
            "qualifiers".to_string(),
            serde_json::Value::Object(qual_obj),
        );
    }

    if let Some(reason) = field
        .unsupported_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        comp_obj.insert("reason".to_string(), json!(reason));
    }

    let comp_confidence = match field.confidence {
        Confidence::Inferred => "inferred",
        Confidence::Community => "community",
        Confidence::Official | Confidence::Unknown => "unknown",
    };
    comp_obj.insert("confidence".to_string(), json!(comp_confidence));

    if !source_url.is_empty() {
        comp_obj.insert("source_url".to_string(), json!(source_url));
    }

    let effective_from = trim_non_empty(obs.effective_from.as_deref());
    let effective_until = trim_non_empty(obs.effective_until.as_deref());
    if let Some(from) = &effective_from {
        ensure!(is_valid_ymd(from), "invalid effective_from date");
    }
    if let Some(until) = &effective_until {
        ensure!(is_valid_ymd(until), "invalid effective_until date");
    }
    if let (Some(from), Some(until)) = (&effective_from, &effective_until) {
        ensure!(from <= until, "effective_from after effective_until");
    }

    let group_key = OfferGroupKey {
        seller_id: seller_id.to_string(),
        seller_role,
        route: trim_non_empty(obs.route.as_deref()),
        operation: trim_non_empty(obs.operation.as_deref()),
        region: trim_non_empty(obs.qualifiers.region.as_deref()),
        tier_name: trim_non_empty(obs.qualifiers.tier_name.as_deref()),
        billing_mode: obs.qualifiers.billing_mode,
        effective_from,
        effective_until,
    };

    let projected = ProjectedComponent {
        json: serde_json::Value::Object(comp_obj),
        state: obs.state,
        billing_direction: obs.direction,
        is_token_meter: is_token_meter(&obs.meter),
        has_credit_issuer: matches!(obs.denomination, Some(Denomination::ProviderCredits { .. })),
        meter,
        direction,
        modality,
        qualifiers: qualifiers_map,
        prompt_min_tokens: obs.qualifiers.prompt_min_tokens,
        prompt_max_tokens: obs.qualifiers.prompt_max_tokens,
    };

    Ok((group_key, projected))
}

fn has_overlapping_prompt_tiers(components: &[ProjectedComponent]) -> bool {
    type TierKey<'a> = (&'a str, &'a str, &'a str, &'a BTreeMap<String, String>);
    type TierBounds = (Option<u64>, Option<u64>);

    let mut groups: BTreeMap<TierKey<'_>, Vec<TierBounds>> = BTreeMap::new();
    for comp in components {
        if comp.prompt_min_tokens.is_some() || comp.prompt_max_tokens.is_some() {
            groups
                .entry((
                    &comp.meter,
                    &comp.direction,
                    &comp.modality,
                    &comp.qualifiers,
                ))
                .or_default()
                .push((comp.prompt_min_tokens, comp.prompt_max_tokens));
        }
    }

    for bounds in groups.values() {
        for (i, &(min_a, max_a)) in bounds.iter().enumerate() {
            for &(min_b, max_b) in &bounds[i + 1..] {
                let overlaps = if min_a.is_none() && min_b.is_none() {
                    max_a == max_b
                } else {
                    let a_start = min_a.unwrap_or(0);
                    let a_end = max_a.unwrap_or(u64::MAX);
                    let b_start = min_b.unwrap_or(0);
                    let b_end = max_b.unwrap_or(u64::MAX);
                    a_start <= a_end && b_start <= b_end && a_start <= b_end && b_start <= a_end
                };
                if overlaps {
                    return true;
                }
            }
        }
    }

    false
}

fn build_component_qualifiers_map(
    qualifiers: &crate::pricing_contract::BillingQualifiers,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Some(v) = trim_non_empty(qualifiers.resolution.as_deref()) {
        map.insert("resolution".to_string(), v);
    }
    if let Some(v) = trim_non_empty(qualifiers.quality.as_deref()) {
        map.insert("quality".to_string(), v);
    }
    if let Some(v) = trim_non_empty(qualifiers.voice_tier.as_deref()) {
        map.insert("voice_tier".to_string(), v);
    }
    if let Some(qty) = qualifiers.minimum_billable_quantity {
        map.insert(
            "minimum_billable_quantity".to_string(),
            qty.to_canonical_string(),
        );
    }
    if let Some(v) = trim_non_empty(qualifiers.rounding_rule.as_deref()) {
        map.insert("rounding_rule".to_string(), v);
    }
    if let Some(v) = trim_non_empty(qualifiers.plan_eligibility.as_deref()) {
        map.insert("plan_eligibility".to_string(), v);
    }
    if let Some(v) = trim_non_empty(qualifiers.notes.as_deref()) {
        map.insert("notes".to_string(), v);
    }
    map
}

fn positive_limit_field(field: &Option<ObservedField<u64>>) -> (Option<u64>, &'static str) {
    match field.as_ref().map(|f| &f.state) {
        Some(FieldState::Known(value)) if *value > 0 => (Some(*value), "known"),
        Some(FieldState::Known(_)) | Some(FieldState::Unknown) | None => (None, "unknown"),
        Some(FieldState::NotApplicable) => (None, "not_applicable"),
    }
}

fn resolve_modalities(
    field: &Option<ObservedField<crate::observation::ObservedModalities>>,
) -> (serde_json::Value, &'static str) {
    const ALLOWED_INPUT: &[&str] = &["text", "image", "audio", "video", "file"];
    const ALLOWED_OUTPUT: &[&str] = &[
        "text",
        "image",
        "audio",
        "video",
        "embedding",
        "music",
        "3d",
        "decision",
    ];

    match field.as_ref().map(|f| &f.state) {
        Some(FieldState::NotApplicable) => (serde_json::Value::Null, "not_applicable"),
        Some(FieldState::Known(obs)) => {
            let Some(input) = normalize_modality_list(&obs.input, ALLOWED_INPUT) else {
                return (serde_json::Value::Null, "unknown");
            };
            let Some(output) = normalize_modality_list(&obs.output, ALLOWED_OUTPUT) else {
                return (serde_json::Value::Null, "unknown");
            };
            (json!({ "input": input, "output": output }), "known")
        }
        Some(FieldState::Unknown) | None => (serde_json::Value::Null, "unknown"),
    }
}

fn normalize_modality_list(items: &[String], allowed: &[&str]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for raw in items {
        let norm = raw.trim().to_ascii_lowercase();
        if !allowed.contains(&norm.as_str()) {
            return None;
        }
        if seen.insert(norm.clone()) {
            out.push(norm);
        }
    }

    if out.is_empty() { None } else { Some(out) }
}

fn resolve_capabilities(
    fields: &[ObservedField<(String, bool)>],
) -> (serde_json::Value, &'static str) {
    if fields.is_empty() {
        return (json!({}), "unknown");
    }

    let mut map: BTreeMap<String, bool> = BTreeMap::new();
    let mut conflicts: HashSet<String> = HashSet::new();
    let mut saw_not_applicable = false;
    let mut saw_unknown = false;

    for field in fields {
        match &field.state {
            FieldState::Known((key, supported)) => {
                let key = key.trim();
                if key.is_empty() {
                    continue;
                }
                if conflicts.contains(key) {
                    continue;
                }
                match map.get(key) {
                    Some(prev) if prev != supported => {
                        map.remove(key);
                        conflicts.insert(key.to_string());
                    }
                    Some(_) => {}
                    None => {
                        map.insert(key.to_string(), *supported);
                    }
                }
            }
            FieldState::NotApplicable => saw_not_applicable = true,
            FieldState::Unknown => saw_unknown = true,
        }
    }

    if !map.is_empty() {
        let mut obj = serde_json::Map::new();
        for (k, v) in map {
            obj.insert(k, serde_json::Value::Bool(v));
        }
        (serde_json::Value::Object(obj), "known")
    } else if saw_not_applicable && !saw_unknown && conflicts.is_empty() {
        (json!({}), "not_applicable")
    } else {
        (json!({}), "unknown")
    }
}

fn resolve_parameters(
    field: &Option<ObservedField<crate::observation::ObservedParameters>>,
) -> (serde_json::Value, &'static str) {
    let empty = || {
        json!({
            "supported": [],
            "rejected": [],
            "deprecated_for_this_model": [],
        })
    };

    match field.as_ref().map(|f| &f.state) {
        Some(FieldState::NotApplicable) => (empty(), "not_applicable"),
        Some(FieldState::Known(params)) => {
            let supported = dedup_non_empty(&params.supported);
            let rejected = dedup_non_empty(&params.rejected);
            let deprecated = dedup_non_empty(&params.deprecated_for_this_model);

            let sup_set: HashSet<&str> = supported.iter().map(String::as_str).collect();
            let rej_set: HashSet<&str> = rejected.iter().map(String::as_str).collect();
            let dep_set: HashSet<&str> = deprecated.iter().map(String::as_str).collect();

            if sup_set.intersection(&rej_set).next().is_some()
                || sup_set.intersection(&dep_set).next().is_some()
                || rej_set.intersection(&dep_set).next().is_some()
            {
                return (empty(), "unknown");
            }

            (
                json!({
                    "supported": supported,
                    "rejected": rejected,
                    "deprecated_for_this_model": deprecated,
                }),
                "known",
            )
        }
        Some(FieldState::Unknown) | None => (empty(), "unknown"),
    }
}

const ALLOWED_ENDPOINT_FAMILIES: &[&str] = &[
    "unknown",
    "chat_completions",
    "responses",
    "custom",
    "agent",
    "search",
    "embeddings",
    "reranking",
    "image_generation",
    "speech",
    "transcription",
    "video_generation",
    "realtime",
    "ocr",
    "music_generation",
    "mesh_generation",
    "decisions",
];

fn normalize_endpoint_family_name(raw: &str) -> &'static str {
    let norm = raw.trim().to_ascii_lowercase();
    ALLOWED_ENDPOINT_FAMILIES
        .iter()
        .copied()
        .find(|candidate| *candidate == norm)
        .unwrap_or("unknown")
}

fn resolve_endpoint_family(field: &Option<ObservedField<String>>) -> &'static str {
    match field.as_ref().map(|f| &f.state) {
        Some(FieldState::Known(value)) => normalize_endpoint_family_name(value),
        Some(FieldState::Unknown) | Some(FieldState::NotApplicable) | None => "unknown",
    }
}

fn resolve_supported_endpoint_families(
    field: &Option<ObservedField<Vec<String>>>,
) -> Vec<&'static str> {
    let Some(FieldState::Known(values)) = field.as_ref().map(|f| &f.state) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for raw in values {
        let norm = normalize_endpoint_family_name(raw);
        if norm != "unknown" && !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

fn resolve_decision_api(
    field: &Option<ObservedField<ObservedDecisionApi>>,
) -> Option<serde_json::Value> {
    const ALLOWED_AVAILABILITY: &[&str] = &[
        "hosted_api",
        "open_weight",
        "hosted_and_open_weight",
        "preview",
        "deprecated",
        "retired",
        "unavailable",
        "unknown",
    ];
    const ALLOWED_PRIMITIVES: &[&str] = &[
        "noul",
        "predicate",
        "boolean",
        "choice",
        "score",
        "box",
        "locate",
        "span",
        "number",
        "rubric",
        "probability",
        "confidence",
    ];
    const ALLOWED_INPUT_MODALITIES: &[&str] = &["text", "json", "image", "audio", "video", "file"];

    let Some(FieldState::Known(obs)) = field.as_ref().map(|f| &f.state) else {
        return None;
    };

    let mut obj = serde_json::Map::new();
    obj.insert("native".to_string(), json!(obs.native));

    if let Some(name) = trim_non_empty(obs.native_name.as_deref()) {
        obj.insert("native_name".to_string(), json!(name));
    }

    let endpoints = dedup_non_empty(&obs.endpoints);
    if !endpoints.is_empty() {
        obj.insert("endpoints".to_string(), json!(endpoints));
    }

    if let Some(avail) = trim_non_empty(obs.availability.as_deref()) {
        let norm = avail.to_ascii_lowercase();
        if ALLOWED_AVAILABILITY.contains(&norm.as_str()) {
            obj.insert("availability".to_string(), json!(norm));
        }
    }

    let primitives: Vec<String> = dedup_non_empty(&obs.primitives)
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| ALLOWED_PRIMITIVES.contains(&s.as_str()))
        .collect();
    if !primitives.is_empty() {
        obj.insert("primitives".to_string(), json!(primitives));
    }

    if let Some(mods) = &obs.supported_input_modalities {
        let filtered: Vec<String> = dedup_non_empty(mods)
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .filter(|s| ALLOWED_INPUT_MODALITIES.contains(&s.as_str()))
            .collect();
        if !filtered.is_empty() {
            obj.insert("supported_input_modalities".to_string(), json!(filtered));
        }
    }

    if let Some(max_q) = obs.max_questions_per_request.filter(|&v| v >= 1) {
        obj.insert("max_questions_per_request".to_string(), json!(max_q));
    }

    if let Some(ctx) = obs.context_window.filter(|&v| v >= 1) {
        obj.insert("context_window".to_string(), json!(ctx));
    }

    if let Some(prob) = obs.probabilities_supported {
        obj.insert("probabilities_supported".to_string(), json!(prob));
    }

    if let Some(conf_sem) = trim_non_empty(obs.confidence_semantics.as_deref()) {
        obj.insert("confidence_semantics".to_string(), json!(conf_sem));
    }

    if let Some(lineage) = trim_non_empty(obs.base_model_lineage.as_deref()) {
        obj.insert("base_model_lineage".to_string(), json!(lineage));
    }

    if let Some(notes) = trim_non_empty(obs.notes.as_deref()) {
        obj.insert("notes".to_string(), json!(notes));
    }

    Some(serde_json::Value::Object(obj))
}

fn derive_candidate_confidence(
    bundle: &ModelObservationBundle,
    catalog_root_existing: Option<&serde_json::Value>,
) -> Result<(Option<String>, String)> {
    if let Some(existing) = catalog_root_existing {
        if let Some(existing_id) = existing.get("id").and_then(|v| v.as_str()) {
            ensure!(
                existing_id == bundle.model_id,
                "catalog_root_existing.id '{}' does not match bundle.model_id '{}'",
                existing_id,
                bundle.model_id
            );
        }
        if let Some(existing_provider) = existing.get("provider").and_then(|v| v.as_str()) {
            ensure!(
                existing_provider == bundle.provider,
                "catalog_root_existing.provider '{}' does not match bundle.provider '{}'",
                existing_provider,
                bundle.provider
            );
        }

        let verified_date = existing
            .get("last_verified")
            .and_then(|v| v.as_str())
            .filter(|s| is_valid_ymd(s));
        let verified_confidence = existing
            .get("confidence")
            .and_then(|v| v.as_str())
            .filter(|s| matches!(*s, "official" | "inferred" | "community" | "unknown"));

        if let (Some(date), Some(conf)) = (verified_date, verified_confidence) {
            return Ok((Some(date.to_string()), conf.to_string()));
        }
    }

    let mut known_confidences = Vec::new();
    collect_known_confidence(&bundle.display_name, &mut known_confidences);
    collect_known_confidence(&bundle.model_family, &mut known_confidences);
    for field in &bundle.aliases {
        if field.state.is_known() {
            known_confidences.push(field.confidence);
        }
    }
    collect_known_confidence(&bundle.replacement, &mut known_confidences);
    collect_known_confidence(&bundle.context_window, &mut known_confidences);
    collect_known_confidence(&bundle.max_output_tokens, &mut known_confidences);
    collect_known_confidence(&bundle.lifecycle_status, &mut known_confidences);
    collect_known_confidence(&bundle.release_date, &mut known_confidences);
    collect_known_confidence(&bundle.deprecation_date, &mut known_confidences);
    collect_known_confidence(&bundle.sunset_date, &mut known_confidences);
    collect_known_confidence(&bundle.modalities, &mut known_confidences);
    for field in &bundle.capabilities {
        if field.state.is_known() {
            known_confidences.push(field.confidence);
        }
    }
    collect_known_confidence(&bundle.parameters, &mut known_confidences);
    collect_known_confidence(&bundle.endpoint_family, &mut known_confidences);
    collect_known_confidence(&bundle.supported_endpoint_families, &mut known_confidences);
    collect_known_confidence(&bundle.decision_api, &mut known_confidences);
    for field in &bundle.pricing_dimensions {
        if field.state.is_known() {
            known_confidences.push(field.confidence);
        }
    }
    collect_known_confidence(&bundle.creator_attribution, &mut known_confidences);

    let candidate_confidence = if !known_confidences.is_empty()
        && known_confidences
            .iter()
            .all(|conf| *conf == Confidence::Inferred)
    {
        "inferred"
    } else {
        "unknown"
    };

    Ok((None, candidate_confidence.to_string()))
}

fn collect_known_confidence<T>(field: &Option<ObservedField<T>>, out: &mut Vec<Confidence>) {
    if let Some(f) = field
        && f.state.is_known()
    {
        out.push(f.confidence);
    }
}

fn validate_against_model_schema(document: &serde_json::Value) -> Result<()> {
    let validator_result = MODEL_SCHEMA_VALIDATOR.get_or_init(|| {
        let schema: serde_json::Value = serde_json::from_str(EMBEDDED_MODEL_SCHEMA)
            .map_err(|e| format!("parsing embedded model.schema.json: {e}"))?;
        jsonschema::validator_for(&schema)
            .map_err(|e| format!("compiling embedded model.schema.json: {e}"))
    });

    let validator = match validator_result {
        Ok(v) => v,
        Err(err) => bail!("{err}"),
    };

    let errors: Vec<String> = validator
        .iter_errors(document)
        .map(|err| err.to_string())
        .collect();
    if !errors.is_empty() {
        bail!(
            "generated candidate failed model.schema.json validation: {}",
            errors.join("; ")
        );
    }
    Ok(())
}

fn default_unit_for_meter(meter: &BillingMeter) -> Result<BillingUnitKind> {
    match meter {
        BillingMeter::InputTokens
        | BillingMeter::OutputTokens
        | BillingMeter::CachedInputTokens
        | BillingMeter::CachedOutputTokens
        | BillingMeter::CacheWriteTokens
        | BillingMeter::BatchInputTokens
        | BillingMeter::BatchOutputTokens
        | BillingMeter::ReasoningTokens
        | BillingMeter::MultimodalInputTokens(_)
        | BillingMeter::MultimodalOutputTokens(_) => Ok(BillingUnitKind::Tokens),
        BillingMeter::CacheStorageTokenHours => Ok(BillingUnitKind::TokenHours),
        BillingMeter::Requests => Ok(BillingUnitKind::Requests),
        BillingMeter::SearchOperations => Ok(BillingUnitKind::SearchOperations),
        BillingMeter::Images => Ok(BillingUnitKind::Images),
        BillingMeter::AudioSeconds => Ok(BillingUnitKind::AudioSeconds),
        BillingMeter::AudioMinutes => Ok(BillingUnitKind::AudioMinutes),
        BillingMeter::Characters => Ok(BillingUnitKind::Characters),
        BillingMeter::VideoSeconds => Ok(BillingUnitKind::VideoSeconds),
        BillingMeter::Pages => Ok(BillingUnitKind::Pages),
        BillingMeter::Documents => Ok(BillingUnitKind::Documents),
        BillingMeter::Assets3d => Ok(BillingUnitKind::Assets3d),
        BillingMeter::GenerationOperations3d => Ok(BillingUnitKind::GenerationOperations3d),
        BillingMeter::TypedDecisions => Ok(BillingUnitKind::TypedDecisions),
        BillingMeter::Credits => Ok(BillingUnitKind::Credits),
        BillingMeter::Custom(name) => {
            ensure!(
                !name.trim().is_empty(),
                "custom billing meter must not be empty"
            );
            Ok(BillingUnitKind::Custom(name.clone()))
        }
    }
}

fn billing_meter_string(meter: &BillingMeter) -> Result<String> {
    match meter {
        BillingMeter::MultimodalInputTokens(modality) => Ok(format!(
            "multimodal_input_tokens_{}",
            token_modality_str(*modality)
        )),
        BillingMeter::MultimodalOutputTokens(modality) => Ok(format!(
            "multimodal_output_tokens_{}",
            token_modality_str(*modality)
        )),
        BillingMeter::Custom(name) => {
            let trimmed = name.trim();
            ensure!(
                !trimmed.is_empty(),
                "custom billing meter must not be empty"
            );
            Ok(format!("custom:{trimmed}"))
        }
        other => serialize_snake_enum(other),
    }
}

fn token_modality_str(modality: TokenModality) -> &'static str {
    match modality {
        TokenModality::Text => "text",
        TokenModality::Image => "image",
        TokenModality::Audio => "audio",
        TokenModality::Video => "video",
        TokenModality::File => "file",
    }
}

fn seller_role_str(role: SellerRole) -> &'static str {
    match role {
        SellerRole::Creator => "creator",
        SellerRole::FirstPartyHost => "first_party_host",
        SellerRole::ThirdPartyHost => "third_party_host",
    }
}

fn billing_mode_str(mode: BillingMode) -> &'static str {
    match mode {
        BillingMode::Sync => "sync",
        BillingMode::Batch => "batch",
        BillingMode::Realtime => "realtime",
        BillingMode::Streaming => "streaming",
    }
}

fn pricing_modality_str(modality: PricingModality) -> &'static str {
    match modality {
        PricingModality::Text => "text",
        PricingModality::Image => "image",
        PricingModality::Audio => "audio",
        PricingModality::Video => "video",
        PricingModality::Document => "document",
        PricingModality::ThreeD => "3d",
        PricingModality::Decision => "decision",
        PricingModality::Multimodal => "multimodal",
        PricingModality::Generic => "generic",
    }
}

fn component_state_str(state: ComponentState) -> &'static str {
    match state {
        ComponentState::KnownPrice => "published",
        ComponentState::KnownFree => "free",
        ComponentState::Unknown => "unknown",
        ComponentState::NotPubliclyPriced => "not_published",
        ComponentState::NotApplicable => "not_applicable",
    }
}

fn serialize_snake_enum<T: Serialize>(value: &T) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(s) if !s.is_empty() => Ok(s),
        other => bail!("expected non-empty string enum serialization, got {other}"),
    }
}

fn optional_valid_date(field: &Option<ObservedField<String>>) -> Option<String> {
    let value = match field.as_ref().map(|f| &f.state) {
        Some(FieldState::Known(v)) => v.trim(),
        Some(FieldState::Unknown) | Some(FieldState::NotApplicable) | None => return None,
    };
    if is_valid_ymd(value) {
        Some(value.to_string())
    } else {
        None
    }
}

fn enforce_date_order(
    release: Option<String>,
    deprecation: Option<String>,
    sunset: Option<String>,
) -> (Option<String>, Option<String>, Option<String>) {
    let deprecation = match (&release, deprecation) {
        (Some(rel), Some(dep)) if rel > &dep => None,
        (_, dep) => dep,
    };
    let sunset = match (&deprecation, &release, sunset) {
        (Some(dep), _, Some(sun)) if dep > &sun => None,
        (_, Some(rel), Some(sun)) if rel > &sun => None,
        (_, _, sun) => sun,
    };
    (release, deprecation, sunset)
}

fn is_valid_ymd(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[0..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let Ok(year) = value[0..4].parse::<u32>() else {
        return false;
    };
    let Ok(month) = value[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = value[8..10].parse::<u32>() else {
        return false;
    };
    if !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let is_leap =
                (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
            if is_leap { 29 } else { 28 }
        }
        _ => return false,
    };
    day <= max_day
}

fn is_http_url(value: &str) -> bool {
    let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    else {
        return false;
    };

    let host = rest.split('/').next().unwrap_or_default();
    !host.is_empty() && host.contains('.') && !rest.contains(char::is_whitespace)
}

fn trim_non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn dedup_non_empty(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ScrapedModel;

    fn candidate() -> ScrapedModel {
        ScrapedModel {
            id: "sample-model".to_string(),
            provider: "sample-provider".to_string(),
            display_name: Some("Sample Model".to_string()),
            source_url: "https://example.com/models?a=one&b=two".to_string(),
            ..ScrapedModel::default()
        }
    }

    #[test]
    fn generated_yaml_preserves_unknown_facts_as_unknown() {
        let yaml = generate_yaml(&candidate(), "2026-11-18");
        let value: serde_json::Value = serde_saphyr::from_str_with_options(
            &yaml,
            serde_saphyr::options! { strict_booleans: true },
        )
        .unwrap();

        assert_eq!(value["context_window"], serde_json::Value::Null);
        assert_eq!(value["context_window_state"], "unknown");
        assert_eq!(value["max_output_tokens"], serde_json::Value::Null);
        assert_eq!(value["status"], "unknown");
        assert_eq!(value["modalities"], serde_json::Value::Null);
        assert_eq!(value["capabilities_state"], "unknown");
        assert_eq!(value["pricing"], serde_json::Value::Null);
        assert_eq!(value["pricing_state"], "unknown");
        assert_eq!(value["last_verified"], serde_json::Value::Null);
        assert_eq!(value["confidence"], "unknown");
        assert_eq!(value["endpoint_family"], "unknown");
        assert_eq!(
            value["sources"][0]["url"],
            "https://example.com/models?a=one&b=two"
        );
        assert!(value["sources"][0].get("last_verified").is_none());
    }

    #[test]
    fn writer_rejects_path_traversal_identifiers() {
        let mut model = candidate();
        model.id = "../outside".to_string();
        let dir = tempfile::tempdir().unwrap();

        assert!(write_model(&model, dir.path(), "2026-11-18").is_err());
        assert!(!dir.path().join("outside.yaml").exists());
    }

    #[test]
    fn generated_yaml_keeps_valid_scraped_limits_and_rejects_zero_as_unknown() {
        let mut model = candidate();
        model.context_window = Some(0);
        model.max_output_tokens = Some(1024);
        let value: serde_json::Value = serde_saphyr::from_str_with_options(
            &generate_yaml(&model, "2026-11-18"),
            serde_saphyr::options! { strict_booleans: true },
        )
        .unwrap();

        assert_eq!(value["context_window"], serde_json::Value::Null);
        assert_eq!(value["context_window_state"], "unknown");
        assert_eq!(value["max_output_tokens"], 1024);
        assert_eq!(value["max_output_tokens_state"], "known");
    }
}

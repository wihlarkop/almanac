use crate::observation::{ObservedModalities, ObservedParameters};
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingMode, BillingQualifiers, BillingScale, BillingUnitKind,
    ChargeComponent, ComponentState, Denomination, ExactDecimal, OfferConfidence, PricingModality,
    PricingOffer, SellerRole, TokenModality,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub provider: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_output_tokens: Option<u64>,
    #[serde(default)]
    pub pricing: Option<PricingEntry>,
    /// Catalog confidence ("official", "inferred", "community", ...). Drives how
    /// the diff treats scraped price drift: verified `official` values are
    /// protected (drift is only flagged for human review), while `inferred`
    /// stubs are safe to enrich.
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub pricing_state: Option<PricingState>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub model_family: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub deprecation_date: Option<String>,
    #[serde(default)]
    pub sunset_date: Option<String>,
    #[serde(default)]
    pub replacement: Option<String>,
    #[serde(default)]
    pub replacement_absence: Option<serde_json::Value>,
    #[serde(default)]
    pub modalities: Option<ObservedModalities>,
    #[serde(default)]
    pub capabilities: Option<BTreeMap<String, bool>>,
    #[serde(default)]
    pub parameters: Option<ObservedParameters>,
    #[serde(default)]
    pub parameters_state: Option<String>,
    #[serde(default)]
    pub last_verified: Option<String>,
    #[serde(default)]
    pub endpoint_family: Option<String>,
    #[serde(default)]
    pub supported_endpoint_families: Option<Vec<String>>,
    #[serde(default)]
    pub decision_api: Option<serde_json::Value>,
    #[serde(default)]
    pub unpriced_reason: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_pricing_offers")]
    pub pricing_offers: Option<Vec<PricingOffer>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CatalogSnapshot {
    pub models: BTreeMap<String, CatalogEntry>,
    pub providers: BTreeSet<String>,
    pub aliases: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PricingState {
    Published,
    Free,
    NotPublished,
    NotApplicable,
    #[default]
    Unknown,
}

impl CatalogEntry {
    /// Whether this entry's data is human-verified and must not be overwritten
    /// by a scraped value without review.
    pub fn is_official(&self) -> bool {
        self.confidence == "official"
    }

    /// Match the API's BE-02 compatibility normalization for legacy records.
    /// Historical all-zero pricing remains unknown unless explicitly marked free.
    pub fn effective_pricing_state(&self) -> PricingState {
        self.pricing_state.unwrap_or_else(|| match &self.pricing {
            None => PricingState::Unknown,
            Some(p) if p.is_all_zero_or_missing() => PricingState::Unknown,
            Some(_) => PricingState::Published,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PricingTierEntry {
    #[serde(default)]
    pub max_prompt_tokens: Option<u64>,
    #[serde(default)]
    pub input: Option<f64>,
    #[serde(default)]
    pub output: Option<f64>,
    #[serde(default)]
    pub cached_input: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PricingEntry {
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub input: Option<f64>,
    #[serde(default)]
    pub output: Option<f64>,
    #[serde(default)]
    pub cached_input: Option<f64>,
    #[serde(default)]
    pub batch_input: Option<f64>,
    #[serde(default)]
    pub batch_output: Option<f64>,
    #[serde(default)]
    pub request_fee: Option<f64>,
    #[serde(default)]
    pub search_fee: Option<f64>,
    #[serde(default)]
    pub reasoning: Option<f64>,
    #[serde(default)]
    pub per_image: Option<f64>,
    #[serde(default)]
    pub per_second: Option<f64>,
    #[serde(default)]
    pub per_minute: Option<f64>,
    #[serde(default)]
    pub per_million_chars: Option<f64>,
    #[serde(default)]
    pub per_page: Option<f64>,
    #[serde(default)]
    pub input_audio: Option<f64>,
    #[serde(default)]
    pub input_image: Option<f64>,
    #[serde(default)]
    pub input_video: Option<f64>,
    #[serde(default)]
    pub output_audio: Option<f64>,
    #[serde(default)]
    pub tiers: Option<Vec<PricingTierEntry>>,
    #[serde(default)]
    pub pricing_notes: Option<String>,
}

impl PricingEntry {
    fn is_all_zero_or_missing(&self) -> bool {
        let top_level_zero = [
            self.input,
            self.output,
            self.cached_input,
            self.batch_input,
            self.batch_output,
            self.request_fee,
            self.search_fee,
            self.reasoning,
            self.per_image,
            self.per_second,
            self.per_minute,
            self.per_million_chars,
            self.per_page,
            self.input_audio,
            self.input_image,
            self.input_video,
            self.output_audio,
        ]
        .into_iter()
        .flatten()
        .all(|value| value == 0.0);

        let tiers_zero = self.tiers.as_ref().is_none_or(|tiers| {
            tiers.iter().all(|tier| {
                [tier.input, tier.output, tier.cached_input]
                    .into_iter()
                    .flatten()
                    .all(|value| value == 0.0)
            })
        });

        top_level_zero && tiers_zero
    }

    pub fn has_non_token_charges(&self) -> bool {
        [
            self.request_fee,
            self.search_fee,
            self.per_image,
            self.per_second,
            self.per_minute,
            self.per_million_chars,
            self.per_page,
            self.input_audio,
            self.input_image,
            self.input_video,
            self.output_audio,
        ]
        .into_iter()
        .flatten()
        .any(|value| value > 0.0)
    }
}

impl CatalogEntry {
    pub fn input_price(&self) -> Option<f64> {
        self.pricing.as_ref()?.input
    }
    pub fn output_price(&self) -> Option<f64> {
        self.pricing.as_ref()?.output
    }
}

pub fn load_catalog(models_dir: &Path) -> Result<HashMap<String, CatalogEntry>> {
    anyhow::ensure!(
        models_dir.is_dir(),
        "catalog root is missing or unreadable: {}",
        models_dir.display()
    );
    let mut map = HashMap::new();
    for entry in WalkDir::new(models_dir).into_iter() {
        let entry = entry.with_context(|| format!("walking catalog {}", models_dir.display()))?;
        if !entry.file_type().is_file() || entry.path().extension().is_none_or(|ext| ext != "yaml")
        {
            continue;
        }
        let content = std::fs::read_to_string(entry.path())
            .with_context(|| format!("reading {}", entry.path().display()))?;
        let model: CatalogEntry = serde_saphyr::from_str(&content)
            .with_context(|| format!("parsing {}", entry.path().display()))?;
        let relative = entry.path().strip_prefix(models_dir)?;
        let path_provider = relative
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        let file_id = entry.path().file_stem().and_then(|s| s.to_str());
        anyhow::ensure!(
            path_provider == Some(model.provider.as_str()),
            "provider/path mismatch for {}",
            entry.path().display()
        );
        anyhow::ensure!(
            file_id == Some(model.id.as_str()),
            "model id/path mismatch for {}",
            entry.path().display()
        );
        anyhow::ensure!(
            !map.contains_key(&model.id),
            "duplicate catalog model id: {}",
            model.id
        );
        map.insert(model.id.clone(), model);
    }
    Ok(map)
}

pub fn load_catalog_snapshot(root: &Path) -> Result<CatalogSnapshot> {
    anyhow::ensure!(
        root.is_dir(),
        "catalog snapshot root is missing or unreadable: {}",
        root.display()
    );

    let mut providers = BTreeSet::new();
    let providers_dir = root.join("providers");
    if providers_dir.exists() {
        anyhow::ensure!(
            providers_dir.is_dir(),
            "providers path is not a directory: {}",
            providers_dir.display()
        );
        let mut paths = Vec::new();
        for entry in WalkDir::new(&providers_dir).max_depth(1).into_iter() {
            let entry =
                entry.with_context(|| format!("walking providers {}", providers_dir.display()))?;
            if entry.file_type().is_file()
                && entry.path().extension().is_some_and(|ext| ext == "yaml")
            {
                paths.push(entry.path().to_path_buf());
            }
        }
        paths.sort();

        #[derive(Deserialize)]
        struct ProviderHeader {
            id: String,
        }

        for path in paths {
            let content = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let header: ProviderHeader = serde_saphyr::from_str(&content)
                .with_context(|| format!("parsing {}", path.display()))?;
            let file_id = path.file_stem().and_then(|s| s.to_str());
            anyhow::ensure!(
                file_id == Some(header.id.as_str()),
                "provider id/path mismatch for {}",
                path.display()
            );
            anyhow::ensure!(
                providers.insert(header.id.clone()),
                "duplicate provider id: {}",
                header.id
            );
        }
    }

    let models_dir = root.join("models");
    let models = if models_dir.exists() {
        load_catalog(&models_dir)?.into_iter().collect()
    } else {
        BTreeMap::new()
    };

    let aliases_path = root.join("aliases.yaml");
    let aliases = if aliases_path.exists() {
        anyhow::ensure!(
            aliases_path.is_file(),
            "aliases path is not a regular file: {}",
            aliases_path.display()
        );
        let content = std::fs::read_to_string(&aliases_path)
            .with_context(|| format!("reading {}", aliases_path.display()))?;
        let dups = crate::catalog_validate::duplicate_alias_keys(&content);
        anyhow::ensure!(
            dups.is_empty(),
            "duplicate alias keys in {}: {}",
            aliases_path.display(),
            dups.join(", ")
        );

        #[derive(Deserialize, Default)]
        struct AliasesFile {
            #[serde(default)]
            aliases: Option<BTreeMap<String, String>>,
        }

        let parsed: AliasesFile = serde_saphyr::from_str(&content)
            .with_context(|| format!("parsing {}", aliases_path.display()))?;
        parsed.aliases.unwrap_or_default()
    } else {
        BTreeMap::new()
    };

    Ok(CatalogSnapshot {
        models,
        providers,
        aliases,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemaPricingOffer {
    seller_id: String,
    seller_role: SellerRole,
    #[serde(default)]
    route: Option<String>,
    #[serde(default)]
    operation: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    tier_name: Option<String>,
    #[serde(default)]
    billing_mode: Option<BillingMode>,
    #[serde(default)]
    effective_from: Option<String>,
    #[serde(default)]
    effective_until: Option<String>,
    components: Vec<SchemaChargeComponent>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    last_verified: Option<String>,
    #[serde(default)]
    confidence: Option<OfferConfidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemaChargeComponent {
    meter: String,
    direction: BillingDirection,
    modality: String,
    state: PricingState,
    #[serde(default)]
    rate: Option<String>,
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    credit_issuer: Option<String>,
    denominator: u64,
    unit: String,
    #[serde(default)]
    prompt_min_tokens: Option<u64>,
    #[serde(default)]
    prompt_max_tokens: Option<u64>,
    #[serde(default)]
    qualifiers: Option<BTreeMap<String, String>>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    confidence: Option<OfferConfidence>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    last_verified: Option<String>,
}

const ALLOWED_QUALIFIER_KEYS: &[&str] = &[
    "region",
    "tier_name",
    "resolution",
    "quality",
    "voice_tier",
    "rounding_rule",
    "plan_eligibility",
    "notes",
    "minimum_billable_quantity",
];

fn validate_optional_http_url(url: Option<&str>, field: &str) -> Result<()> {
    if let Some(value) = url {
        anyhow::ensure!(
            crate::catalog_validate::is_http_url(value),
            "{field} '{value}' must be an http(s) URL"
        );
    }
    Ok(())
}

fn validate_optional_ymd(date: Option<&str>, field: &str) -> Result<()> {
    if let Some(value) = date {
        anyhow::ensure!(
            crate::catalog_validate::is_valid_ymd(value),
            "{field} '{value}' must be a valid YYYY-MM-DD date"
        );
    }
    Ok(())
}

fn parse_schema_exact_decimal(raw: &str, field: &str) -> Result<ExactDecimal> {
    anyhow::ensure!(
        raw.len() <= 64,
        "{field} exceeds maximum length of 64 characters"
    );
    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw, None),
    };
    anyhow::ensure!(
        !int_part.is_empty()
            && int_part.bytes().all(|b| b.is_ascii_digit())
            && frac_part.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit())),
        "{field} '{raw}' must match ^\\d+(\\.\\d+)?$"
    );
    ExactDecimal::parse(raw).map_err(anyhow::Error::from)
}

/// Parses and validates a schema-formatted `pricing_offers[*]` JSON/YAML value into a canonical `PricingOffer`.
pub(crate) fn validate_schema_pricing_offer_value(
    value: &serde_json::Value,
) -> Result<PricingOffer> {
    let schema_offer: SchemaPricingOffer =
        serde_json::from_value(value.clone()).context("invalid pricing_offers entry structure")?;
    convert_schema_offer(schema_offer)
}

fn deserialize_opt_pricing_offers<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<Vec<PricingOffer>>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw: Option<Vec<serde_json::Value>> = Option::deserialize(deserializer)?;
    let Some(items) = raw else {
        return Ok(None);
    };
    let mut offers = Vec::with_capacity(items.len());
    for item in items {
        let offer = validate_schema_pricing_offer_value(&item).map_err(de::Error::custom)?;
        offers.push(offer);
    }
    Ok(Some(offers))
}

fn convert_schema_offer(raw: SchemaPricingOffer) -> Result<PricingOffer> {
    anyhow::ensure!(
        !raw.components.is_empty(),
        "pricing offer must contain at least one component"
    );
    validate_optional_http_url(raw.source_url.as_deref(), "offer.source_url")?;
    validate_optional_ymd(raw.last_verified.as_deref(), "offer.last_verified")?;
    validate_optional_ymd(raw.effective_from.as_deref(), "offer.effective_from")?;
    validate_optional_ymd(raw.effective_until.as_deref(), "offer.effective_until")?;

    let mut components = Vec::with_capacity(raw.components.len());
    let mut component_confidences = Vec::with_capacity(raw.components.len());
    let mut offer_source_url = raw.source_url;
    let mut offer_last_verified = raw.last_verified;

    for (comp_idx, comp) in raw.components.into_iter().enumerate() {
        validate_optional_http_url(
            comp.source_url.as_deref(),
            &format!("components[{comp_idx}].source_url"),
        )?;
        validate_optional_ymd(
            comp.last_verified.as_deref(),
            &format!("components[{comp_idx}].last_verified"),
        )?;
        component_confidences.push(comp.confidence.unwrap_or(OfferConfidence::Unknown));
        if offer_source_url.is_none() {
            offer_source_url = comp.source_url.clone();
        }
        if offer_last_verified.is_none() {
            offer_last_verified = comp.last_verified.clone();
        }
        let meter = parse_billing_meter(&comp.meter)?;
        let modality = parse_pricing_modality(&comp.modality)?;
        let unit = parse_billing_unit(&comp.unit)?;
        let scale = BillingScale::new(comp.denominator, unit)?;
        let state = ComponentState::from_legacy_state(comp.state);
        let rate = comp
            .rate
            .as_deref()
            .map(|r| parse_schema_exact_decimal(r, &format!("components[{comp_idx}].rate")))
            .transpose()?;
        let denomination = match (comp.currency, comp.credit_issuer) {
            (Some(_), Some(_)) => {
                anyhow::bail!("component cannot specify both currency and credit_issuer")
            }
            (Some(curr), None) => Some(Denomination::iso_currency(curr)?),
            (None, Some(issuer)) => Some(Denomination::provider_credits(issuer)?),
            (None, None) => None,
        };
        let mut qualifiers = BillingQualifiers {
            region: raw.region.clone(),
            tier_name: raw.tier_name.clone(),
            prompt_min_tokens: comp.prompt_min_tokens,
            prompt_max_tokens: comp.prompt_max_tokens,
            billing_mode: raw.billing_mode,
            ..Default::default()
        };
        if let Some(map) = comp.qualifiers {
            for key in map.keys() {
                anyhow::ensure!(
                    ALLOWED_QUALIFIER_KEYS.contains(&key.as_str()),
                    "components[{comp_idx}].qualifiers contains unsupported key '{key}'"
                );
            }
            if let Some(v) = map.get("region") {
                qualifiers.region = Some(v.clone());
            }
            if let Some(v) = map.get("tier_name") {
                qualifiers.tier_name = Some(v.clone());
            }
            if let Some(v) = map.get("resolution") {
                qualifiers.resolution = Some(v.clone());
            }
            if let Some(v) = map.get("quality") {
                qualifiers.quality = Some(v.clone());
            }
            if let Some(v) = map.get("voice_tier") {
                qualifiers.voice_tier = Some(v.clone());
            }
            if let Some(v) = map.get("rounding_rule") {
                qualifiers.rounding_rule = Some(v.clone());
            }
            if let Some(v) = map.get("plan_eligibility") {
                qualifiers.plan_eligibility = Some(v.clone());
            }
            if let Some(v) = map.get("notes") {
                qualifiers.notes = Some(v.clone());
            }
            if let Some(v) = map.get("minimum_billable_quantity") {
                qualifiers.minimum_billable_quantity = Some(parse_schema_exact_decimal(
                    v,
                    &format!("components[{comp_idx}].qualifiers.minimum_billable_quantity"),
                )?);
            }
        }

        let built = ChargeComponent {
            meter,
            direction: comp.direction,
            modality,
            state,
            rate,
            denomination,
            scale: Some(scale),
            qualifiers,
            included_allowance: None,
            additive: true,
            reason: comp.reason,
        };
        built.validate()?;
        components.push(built);
    }

    let confidence = match raw.confidence {
        Some(conf) => conf,
        None => {
            let mut iter = component_confidences.iter().copied();
            match iter.next() {
                Some(first) if iter.all(|c| c == first) => first,
                _ => OfferConfidence::Unknown,
            }
        }
    };

    let offer = PricingOffer {
        seller_id: raw.seller_id,
        seller_role: raw.seller_role,
        route: raw.route,
        operation: raw.operation,
        effective_from: raw.effective_from,
        effective_until: raw.effective_until,
        components,
        source_url: offer_source_url,
        source_location: None,
        observed_at: None,
        last_verified: offer_last_verified,
        confidence,
    };
    offer.validate()?;
    Ok(offer)
}

pub(crate) fn parse_billing_meter(raw: &str) -> Result<BillingMeter> {
    if let Some(custom) = raw.strip_prefix("custom:") {
        let trimmed = custom.trim();
        anyhow::ensure!(
            !trimmed.is_empty(),
            "custom billing meter must not be empty"
        );
        return Ok(BillingMeter::Custom(custom.to_string()));
    }
    if let Some(modality) = raw.strip_prefix("multimodal_input_tokens_") {
        return Ok(BillingMeter::MultimodalInputTokens(parse_token_modality(
            modality,
        )?));
    }
    if let Some(modality) = raw.strip_prefix("multimodal_output_tokens_") {
        return Ok(BillingMeter::MultimodalOutputTokens(parse_token_modality(
            modality,
        )?));
    }
    match serde_json::from_value::<BillingMeter>(serde_json::Value::String(raw.to_string())) {
        Ok(m) => Ok(m),
        Err(_) => {
            anyhow::ensure!(!raw.trim().is_empty(), "billing meter must not be empty");
            Ok(BillingMeter::Custom(raw.to_string()))
        }
    }
}

fn parse_token_modality(raw: &str) -> Result<TokenModality> {
    match raw {
        "text" => Ok(TokenModality::Text),
        "image" => Ok(TokenModality::Image),
        "audio" => Ok(TokenModality::Audio),
        "video" => Ok(TokenModality::Video),
        "file" => Ok(TokenModality::File),
        _ => anyhow::bail!("unknown token modality '{raw}'"),
    }
}

fn parse_pricing_modality(raw: &str) -> Result<PricingModality> {
    if raw == "3d" {
        return Ok(PricingModality::ThreeD);
    }
    serde_json::from_value::<PricingModality>(serde_json::Value::String(raw.to_string()))
        .with_context(|| format!("unknown pricing modality '{raw}'"))
}

pub(crate) fn parse_billing_unit(raw: &str) -> Result<BillingUnitKind> {
    if let Some(custom) = raw.strip_prefix("custom:") {
        let trimmed = custom.trim();
        anyhow::ensure!(!trimmed.is_empty(), "custom billing unit must not be empty");
        return Ok(BillingUnitKind::Custom(custom.to_string()));
    }
    match serde_json::from_value::<BillingUnitKind>(serde_json::Value::String(raw.to_string())) {
        Ok(u) => Ok(u),
        Err(_) => {
            anyhow::ensure!(!raw.trim().is_empty(), "billing unit must not be empty");
            Ok(BillingUnitKind::Custom(raw.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(input: Option<f64>, per_minute: Option<f64>) -> CatalogEntry {
        CatalogEntry {
            id: "m".into(),
            provider: "p".into(),
            status: "active".into(),
            context_window: None,
            max_output_tokens: None,
            pricing: Some(PricingEntry {
                currency: Some("USD".into()),
                input,
                output: None,
                per_minute,
                per_million_chars: None,
                ..Default::default()
            }),
            confidence: "official".into(),
            pricing_state: Some(PricingState::Published),
            ..Default::default()
        }
    }

    #[test]
    fn input_price_does_not_fall_back_to_a_different_billing_unit() {
        // Audio minute rates cannot be compared to per-token observations.
        assert_eq!(entry(None, Some(0.0065)).input_price(), None);
    }

    #[test]
    fn input_price_prefers_a_real_token_price() {
        assert_eq!(entry(Some(0.95), Some(0.0065)).input_price(), Some(0.95));
    }

    #[test]
    fn input_price_keeps_zero_as_a_value_when_explicitly_present() {
        assert_eq!(entry(Some(0.0), Some(0.0065)).input_price(), Some(0.0));
    }

    #[test]
    fn explicit_null_and_omitted_pricing_load_as_unknown() {
        for yaml in [
            "id: m\nprovider: p\npricing: null\n",
            "id: m\nprovider: p\n",
        ] {
            let parsed: CatalogEntry = serde_saphyr::from_str(yaml).unwrap();
            assert!(parsed.pricing.is_none());
            assert_eq!(parsed.pricing_state, None);
            assert_eq!(parsed.effective_pricing_state(), PricingState::Unknown);
            assert_eq!(parsed.input_price(), None);
        }
    }

    #[test]
    fn pricing_state_normalization_matches_api_legacy_semantics() {
        let cases = [
            (
                "pricing: { currency: USD, input: 1.25 }",
                None,
                PricingState::Published,
            ),
            (
                "pricing: { currency: USD, input: 0, output: 0 }",
                None,
                PricingState::Unknown,
            ),
            ("pricing: null", None, PricingState::Unknown),
            ("", None, PricingState::Unknown),
            (
                "pricing: null\npricing_state: unknown",
                Some(PricingState::Unknown),
                PricingState::Unknown,
            ),
            (
                "pricing: { currency: USD, input: 0, output: 0 }\npricing_state: free",
                Some(PricingState::Free),
                PricingState::Free,
            ),
            (
                "pricing: null\npricing_state: not_published",
                Some(PricingState::NotPublished),
                PricingState::NotPublished,
            ),
            (
                "pricing: null\npricing_state: not_applicable",
                Some(PricingState::NotApplicable),
                PricingState::NotApplicable,
            ),
        ];

        for (fields, expected_explicit, expected_effective) in cases {
            let yaml = format!("id: m\nprovider: p\n{fields}\n");
            let parsed: CatalogEntry = serde_saphyr::from_str(&yaml).unwrap();
            assert_eq!(parsed.pricing_state, expected_explicit, "{fields}");
            assert_eq!(
                parsed.effective_pricing_state(),
                expected_effective,
                "{fields}"
            );
        }
    }
}

use crate::model::ScrapedModel;
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingQualifiers, BillingScale, BillingUnitKind,
    ComponentState, Denomination, ExactDecimal, PricingModality, SellerRole,
};
use crate::sources::{FieldCapability, SourceAuthority, SourceKind};
use serde::{Deserialize, Serialize};

/// Maximum UTF-8 byte length (and consequently maximum Unicode scalar count)
/// permitted for any stored raw excerpt.
pub const MAX_RAW_EXCERPT_BYTES: usize = 256;

/// Evidence confidence level for an observed catalog fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Official,
    Inferred,
    Community,
    #[default]
    Unknown,
}

/// Three-valued state wrapper distinguishing known observations from unknown or
/// explicitly inapplicable fields.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldState<T> {
    Known(T),
    #[default]
    Unknown,
    NotApplicable,
}

impl<T> FieldState<T> {
    pub fn is_known(&self) -> bool {
        matches!(self, Self::Known(_))
    }

    pub fn as_known(&self) -> Option<&T> {
        match self {
            Self::Known(value) => Some(value),
            Self::Unknown | Self::NotApplicable => None,
        }
    }

    pub fn into_known(self) -> Option<T> {
        match self {
            Self::Known(value) => Some(value),
            Self::Unknown | Self::NotApplicable => None,
        }
    }
}

/// Typed observation of a single field extracted from a specific source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedField<T> {
    pub state: FieldState<T>,
    pub raw_excerpt: Option<String>,
    pub source_id: String,
    pub source_url: String,
    pub source_kind: SourceKind,
    pub retrieved_at: String,
    pub parser_id: String,
    pub parser_version: String,
    pub confidence: Confidence,
    pub unsupported_reason: Option<String>,
}

/// Observed model lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservedLifecycle {
    Active,
    Deprecating,
    Deprecated,
    Retired,
    #[default]
    Unknown,
}

/// Observed input and output modalities for a model.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObservedModalities {
    pub input: Vec<String>,
    pub output: Vec<String>,
}

/// Observed parameter compatibility lists for a model.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObservedParameters {
    pub supported: Vec<String>,
    pub rejected: Vec<String>,
    pub deprecated_for_this_model: Vec<String>,
}

/// Observed native Decision API / System One metadata for a model.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObservedDecisionApi {
    pub native: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub primitives: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supported_input_modalities: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_questions_per_request: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probabilities_supported: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_semantics: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_model_lineage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// First-party creator attribution evidence for a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreatorAttribution {
    pub claimed_creator: String,
    pub authority: SourceAuthority,
    pub evidence_url: String,
    pub note: Option<String>,
}

/// Scoped pricing dimension observation aligned with the BE-10 pricing contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PricingDimensionObservation {
    pub seller_id: String,
    pub seller_role: Option<SellerRole>,
    pub route: Option<String>,
    pub operation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_until: Option<String>,
    pub meter: BillingMeter,
    pub direction: BillingDirection,
    pub modality: PricingModality,
    pub state: ComponentState,
    pub rate: Option<ExactDecimal>,
    pub denomination: Option<Denomination>,
    pub scale: Option<BillingScale>,
    pub qualifiers: BillingQualifiers,
}

/// Complete set of typed field observations extracted for one model from one source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelObservationBundle {
    pub provider: String,
    pub model_id: String,
    pub source_id: String,
    pub source_url: String,
    pub source_kind: SourceKind,
    pub retrieved_at: String,
    pub parser_id: String,
    pub parser_version: String,
    pub display_name: Option<ObservedField<String>>,
    pub model_family: Option<ObservedField<String>>,
    pub aliases: Vec<ObservedField<String>>,
    pub replacement: Option<ObservedField<String>>,
    pub context_window: Option<ObservedField<u64>>,
    pub max_output_tokens: Option<ObservedField<u64>>,
    pub lifecycle_status: Option<ObservedField<ObservedLifecycle>>,
    pub release_date: Option<ObservedField<String>>,
    pub deprecation_date: Option<ObservedField<String>>,
    pub sunset_date: Option<ObservedField<String>>,
    pub modalities: Option<ObservedField<ObservedModalities>>,
    pub capabilities: Vec<ObservedField<(String, bool)>>,
    pub parameters: Option<ObservedField<ObservedParameters>>,
    pub endpoint_family: Option<ObservedField<String>>,
    #[serde(default)]
    pub supported_endpoint_families: Option<ObservedField<Vec<String>>>,
    #[serde(default)]
    pub decision_api: Option<ObservedField<ObservedDecisionApi>>,
    pub pricing_dimensions: Vec<ObservedField<PricingDimensionObservation>>,
    pub creator_attribution: Option<ObservedField<CreatorAttribution>>,
    pub unsupported_fields: Vec<(FieldCapability, String)>,
}

/// Sanitize control characters and newlines and bound an excerpt to at most
/// 256 UTF-8 bytes (and <= 256 chars) on a valid UTF-8 character boundary.
pub fn bound_excerpt(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_RAW_EXCERPT_BYTES));
    let mut pending_space = false;

    for ch in raw.chars() {
        // Collapse newlines, tabs, and whitespace runs to a single ASCII space;
        // drop all other control characters.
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
            if out.len() + 1 > MAX_RAW_EXCERPT_BYTES {
                break;
            }
            out.push(' ');
            pending_space = false;
        }
        if out.len() + ch.len_utf8() > MAX_RAW_EXCERPT_BYTES {
            break;
        }
        out.push(ch);
    }

    out
}

fn bound_optional_excerpt(raw: Option<&str>) -> Option<String> {
    raw.map(bound_excerpt).filter(|s| !s.is_empty())
}

impl ModelObservationBundle {
    /// Convert a legacy `ScrapedModel` into a typed `ModelObservationBundle`.
    ///
    /// Legacy spider outputs always carry `Confidence::Unknown` and never
    /// synthesize missing metadata. Numeric pricing observations are preserved
    /// as `PricingDimensionObservation` only when both `price_currency` and
    /// `price_unit` are explicitly present and non-empty (and the rate is
    /// finite and strictly positive); otherwise pricing remains `Unknown`
    /// with an explanatory `unsupported_reason`.
    pub fn from_legacy_scraped_model(
        m: &ScrapedModel,
        source_id: &str,
        retrieved_at: &str,
        parser_id: &str,
        parser_version: &str,
    ) -> Self {
        let field_meta = LegacyFieldMeta {
            source_url: &m.source_url,
            source_id,
            retrieved_at,
            parser_id,
            parser_version,
        };

        let display_name = m
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|name| {
                make_legacy_observed_field(
                    &field_meta,
                    FieldState::Known(name.to_string()),
                    Some(name),
                    None,
                )
            });

        let context_window = m.context_window.map(|limit| {
            let raw = limit.to_string();
            if limit > 0 {
                make_legacy_observed_field(&field_meta, FieldState::Known(limit), Some(&raw), None)
            } else {
                make_legacy_observed_field(
                    &field_meta,
                    FieldState::Unknown,
                    Some(&raw),
                    Some(
                        "legacy ScrapedModel reported zero context_window; treated as unknown"
                            .to_string(),
                    ),
                )
            }
        });

        let max_output_tokens = m.max_output_tokens.map(|limit| {
            let raw = limit.to_string();
            if limit > 0 {
                make_legacy_observed_field(&field_meta, FieldState::Known(limit), Some(&raw), None)
            } else {
                make_legacy_observed_field(
                    &field_meta,
                    FieldState::Unknown,
                    Some(&raw),
                    Some(
                        "legacy ScrapedModel reported zero max_output_tokens; treated as unknown"
                            .to_string(),
                    ),
                )
            }
        });

        let mut unsupported_fields = vec![
            (
                FieldCapability::ModelFamily,
                "legacy ScrapedModel does not capture model_family".to_string(),
            ),
            (
                FieldCapability::Alias,
                "legacy ScrapedModel does not capture aliases".to_string(),
            ),
            (
                FieldCapability::Replacement,
                "legacy ScrapedModel does not capture replacement".to_string(),
            ),
            (
                FieldCapability::LifecycleStatus,
                "legacy ScrapedModel does not capture lifecycle_status".to_string(),
            ),
            (
                FieldCapability::ReleaseDate,
                "legacy ScrapedModel does not capture release_date".to_string(),
            ),
            (
                FieldCapability::DeprecationDate,
                "legacy ScrapedModel does not capture deprecation_date".to_string(),
            ),
            (
                FieldCapability::SunsetDate,
                "legacy ScrapedModel does not capture sunset_date".to_string(),
            ),
            (
                FieldCapability::Modalities,
                "legacy ScrapedModel does not capture modalities".to_string(),
            ),
            (
                FieldCapability::Capabilities,
                "legacy ScrapedModel does not capture capabilities".to_string(),
            ),
            (
                FieldCapability::Parameters,
                "legacy ScrapedModel does not capture parameters".to_string(),
            ),
            (
                FieldCapability::EndpointFamily,
                "legacy ScrapedModel does not capture endpoint_family".to_string(),
            ),
            (
                FieldCapability::SupportedEndpointFamilies,
                "legacy ScrapedModel does not capture supported_endpoint_families".to_string(),
            ),
            (
                FieldCapability::DecisionApi,
                "legacy ScrapedModel does not capture decision_api".to_string(),
            ),
        ];

        let make_pricing_field =
            |state, raw_excerpt: Option<&str>, unsupported_reason: Option<String>| {
                make_legacy_observed_field(&field_meta, state, raw_excerpt, unsupported_reason)
            };
        let pricing_dimensions =
            legacy_pricing_observations(m, &make_pricing_field, &mut unsupported_fields);

        Self {
            provider: m.provider.clone(),
            model_id: m.id.clone(),
            source_id: source_id.to_string(),
            source_url: m.source_url.clone(),
            source_kind: SourceKind::LegacySpider,
            retrieved_at: retrieved_at.to_string(),
            parser_id: parser_id.to_string(),
            parser_version: parser_version.to_string(),
            display_name,
            model_family: None,
            aliases: Vec::new(),
            replacement: None,
            context_window,
            max_output_tokens,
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
            creator_attribution: None,
            unsupported_fields,
        }
    }
}

struct LegacyFieldMeta<'a> {
    source_url: &'a str,
    source_id: &'a str,
    retrieved_at: &'a str,
    parser_id: &'a str,
    parser_version: &'a str,
}

fn make_legacy_observed_field<T>(
    meta: &LegacyFieldMeta<'_>,
    state: FieldState<T>,
    raw_excerpt: Option<&str>,
    unsupported_reason: Option<String>,
) -> ObservedField<T> {
    ObservedField {
        state,
        raw_excerpt: bound_optional_excerpt(raw_excerpt),
        source_id: meta.source_id.to_string(),
        source_url: meta.source_url.to_string(),
        source_kind: SourceKind::LegacySpider,
        retrieved_at: meta.retrieved_at.to_string(),
        parser_id: meta.parser_id.to_string(),
        parser_version: meta.parser_version.to_string(),
        confidence: Confidence::Unknown,
        unsupported_reason,
    }
}

fn legacy_pricing_observations<F>(
    m: &ScrapedModel,
    make_field: &F,
    unsupported_fields: &mut Vec<(FieldCapability, String)>,
) -> Vec<ObservedField<PricingDimensionObservation>>
where
    F: Fn(
        FieldState<PricingDimensionObservation>,
        Option<&str>,
        Option<String>,
    ) -> ObservedField<PricingDimensionObservation>,
{
    let currency = m
        .price_currency
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let unit = m
        .price_unit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let has_numeric =
        m.input_price.is_some() || m.output_price.is_some() || !m.input_price_candidates.is_empty();

    let raw_summary = if has_numeric {
        Some(format!(
            "input={:?}, output={:?}, candidates={:?}, currency={:?}, unit={:?}",
            m.input_price, m.output_price, m.input_price_candidates, m.price_currency, m.price_unit
        ))
    } else {
        None
    };

    let (Some(currency), Some(unit)) = (currency, unit) else {
        let reason = if has_numeric {
            "legacy numeric pricing lacks explicit price_currency and price_unit".to_string()
        } else {
            "legacy ScrapedModel contains no pricing observation".to_string()
        };
        unsupported_fields.push((FieldCapability::Pricing, reason.clone()));
        return vec![make_field(
            FieldState::Unknown,
            raw_summary.as_deref(),
            Some(reason),
        )];
    };

    if !has_numeric {
        let reason =
            "legacy ScrapedModel specifies currency/unit without numeric rates".to_string();
        unsupported_fields.push((FieldCapability::Pricing, reason.clone()));
        return vec![make_field(FieldState::Unknown, None, Some(reason))];
    }

    let Some((meter, modality, scale)) = parse_legacy_unit(unit) else {
        let reason = format!("unsupported legacy price_unit '{unit}'");
        unsupported_fields.push((FieldCapability::Pricing, reason.clone()));
        return vec![make_field(
            FieldState::Unknown,
            raw_summary.as_deref(),
            Some(reason),
        )];
    };

    let mut observations = Vec::new();

    if let Some(input_rate) = m.input_price {
        let input_meter = if matches!(meter, BillingMeter::OutputTokens) {
            BillingMeter::InputTokens
        } else {
            meter.clone()
        };
        observations.push(build_legacy_rate_observation(
            m,
            currency,
            unit,
            &input_meter,
            &modality,
            scale.as_ref(),
            BillingDirection::Input,
            None,
            input_rate,
            make_field,
        ));
    }

    for (idx, candidate_rate) in m.input_price_candidates.iter().copied().enumerate() {
        if m.input_price
            .is_some_and(|primary| (primary - candidate_rate).abs() <= f64::EPSILON)
        {
            continue;
        }
        let input_meter = if matches!(meter, BillingMeter::OutputTokens) {
            BillingMeter::InputTokens
        } else {
            meter.clone()
        };
        observations.push(build_legacy_rate_observation(
            m,
            currency,
            unit,
            &input_meter,
            &modality,
            scale.as_ref(),
            BillingDirection::Input,
            Some(format!("legacy_candidate_{idx}")),
            candidate_rate,
            make_field,
        ));
    }

    if let Some(output_rate) = m.output_price {
        let output_meter = if matches!(meter, BillingMeter::InputTokens) {
            BillingMeter::OutputTokens
        } else {
            meter.clone()
        };
        observations.push(build_legacy_rate_observation(
            m,
            currency,
            unit,
            &output_meter,
            &modality,
            scale.as_ref(),
            BillingDirection::Output,
            None,
            output_rate,
            make_field,
        ));
    }

    observations
}

#[allow(clippy::too_many_arguments)]
fn build_legacy_rate_observation<F>(
    m: &ScrapedModel,
    currency: &str,
    unit: &str,
    meter: &BillingMeter,
    modality: &PricingModality,
    scale: Option<&BillingScale>,
    direction: BillingDirection,
    route: Option<String>,
    rate: f64,
    make_field: &F,
) -> ObservedField<PricingDimensionObservation>
where
    F: Fn(
        FieldState<PricingDimensionObservation>,
        Option<&str>,
        Option<String>,
    ) -> ObservedField<PricingDimensionObservation>,
{
    let raw = format!("{rate} {currency} {unit}");
    if !rate.is_finite() || rate < 0.0 {
        return make_field(
            FieldState::Unknown,
            Some(&raw),
            Some("legacy numeric rate is non-finite or negative; treated as unknown".to_string()),
        );
    }

    if rate == 0.0 {
        return make_field(
            FieldState::Unknown,
            Some(&raw),
            Some(
                "legacy zero price cannot establish a free tier without explicit pricing_state"
                    .to_string(),
            ),
        );
    }

    let Some(decimal_str) = format_finite_decimal(rate) else {
        return make_field(
            FieldState::Unknown,
            Some(&raw),
            Some("failed to format legacy numeric rate as an exact decimal".to_string()),
        );
    };

    let Some(parsed_rate) = ExactDecimal::parse(&decimal_str).ok() else {
        return make_field(
            FieldState::Unknown,
            Some(&raw),
            Some("legacy numeric rate rejected by ExactDecimal::parse".to_string()),
        );
    };

    let Ok(denomination) = Denomination::iso_currency(currency.to_ascii_uppercase()) else {
        return make_field(
            FieldState::Unknown,
            Some(&raw),
            Some(format!(
                "invalid legacy ISO currency '{currency}'; treated as unknown"
            )),
        );
    };

    let observation = PricingDimensionObservation {
        seller_id: m.provider.clone(),
        seller_role: None,
        route,
        operation: None,
        effective_from: None,
        effective_until: None,
        meter: meter.clone(),
        direction,
        modality: *modality,
        state: ComponentState::KnownPrice,
        rate: Some(parsed_rate),
        denomination: Some(denomination),
        scale: scale.cloned(),
        qualifiers: BillingQualifiers::default(),
    };

    make_field(FieldState::Known(observation), Some(&raw), None)
}

fn parse_legacy_unit(unit: &str) -> Option<(BillingMeter, PricingModality, Option<BillingScale>)> {
    match unit.to_ascii_lowercase().as_str() {
        "per_million_tokens" | "per_1m_tokens" => Some((
            BillingMeter::InputTokens,
            PricingModality::Text,
            Some(BillingScale::per_million_tokens()),
        )),
        "per_thousand_tokens" | "per_1k_tokens" => Some((
            BillingMeter::InputTokens,
            PricingModality::Text,
            Some(BillingScale::per_1k_tokens()),
        )),
        "per_minute" => Some((
            BillingMeter::AudioMinutes,
            PricingModality::Audio,
            Some(BillingScale::per_one(BillingUnitKind::AudioMinutes)),
        )),
        "per_second" => Some((
            BillingMeter::AudioSeconds,
            PricingModality::Audio,
            Some(BillingScale::per_one(BillingUnitKind::AudioSeconds)),
        )),
        "per_million_chars" | "per_million_characters" => Some((
            BillingMeter::Characters,
            PricingModality::Audio,
            Some(BillingScale::per_million(BillingUnitKind::Characters)),
        )),
        "per_image" => Some((
            BillingMeter::Images,
            PricingModality::Image,
            Some(BillingScale::per_one(BillingUnitKind::Images)),
        )),
        "per_request" => Some((
            BillingMeter::Requests,
            PricingModality::Generic,
            Some(BillingScale::per_one(BillingUnitKind::Requests)),
        )),
        _ => None,
    }
}

fn format_finite_decimal(value: f64) -> Option<String> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    if value == 0.0 {
        return Some("0".to_string());
    }
    let s = value.to_string();
    if !s.contains(['e', 'E']) {
        return Some(s);
    }
    // Expand scientific notation cleanly for very small/large positive floats.
    let mut parts = s.split(['e', 'E']);
    let mantissa = parts.next()?;
    let exp: i32 = parts.next()?.parse().ok()?;
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let dot_pos = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let new_pos = dot_pos + exp;

    if new_pos <= 0 {
        let zeros = "0".repeat((-new_pos) as usize);
        let trimmed = digits.trim_end_matches('0');
        if trimmed.is_empty() {
            Some("0".to_string())
        } else {
            Some(format!("0.{zeros}{trimmed}"))
        }
    } else if (new_pos as usize) >= digits.len() {
        let zeros = "0".repeat((new_pos as usize) - digits.len());
        Some(format!("{digits}{zeros}"))
    } else {
        let (int_part, frac_part) = digits.split_at(new_pos as usize);
        let frac_trimmed = frac_part.trim_end_matches('0');
        if frac_trimmed.is_empty() {
            Some(int_part.to_string())
        } else {
            Some(format!("{int_part}.{frac_trimmed}"))
        }
    }
}

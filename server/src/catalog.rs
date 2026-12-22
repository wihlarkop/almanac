use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Whether an alias target or replacement names an existing model, either by unqualified id or as
/// `provider/id`.
pub(crate) fn model_reference_exists(
    reference: &str,
    model_ids: &HashSet<&str>,
    identities: &HashSet<(&str, &str)>,
) -> bool {
    model_ids.contains(reference)
        || reference
            .split_once('/')
            .is_some_and(|identity| identities.contains(&identity))
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct Provider {
    pub id: String,
    pub display_name: String,
    pub website: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub api_docs: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct Model {
    pub id: String,
    pub provider: String,
    pub display_name: String,
    pub status: ModelStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub release_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub deprecation_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub sunset_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub replacement: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub replacement_absence: Option<ReplacementAbsence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub context_window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub context_window_state: Option<MetadataState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub max_output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub max_output_tokens_state: Option<MetadataState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub modalities: Option<Modalities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub modalities_state: Option<MetadataState>,
    pub capabilities: HashMap<String, bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub capabilities_state: Option<MetadataState>,
    pub parameters: ModelParameters,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub parameters_state: Option<MetadataState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub pricing: Option<Pricing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub pricing_state: Option<PricingState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub unpriced_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub pricing_offers: Option<Vec<PricingOfferDto>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub last_verified: Option<String>,
    pub confidence: Confidence,
    pub endpoint_family: EndpointFamily,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub supported_endpoint_families: Option<Vec<EndpointFamily>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub decision_api: Option<DecisionApi>,
    pub sources: Vec<Source>,
}

impl Model {
    pub fn supports_endpoint_family(&self, family: &str) -> bool {
        self.endpoint_family.as_str() == family
            || self
                .supported_endpoint_families
                .as_ref()
                .is_some_and(|families| families.iter().any(|ef| ef.as_str() == family))
    }

    pub fn supports_native_decisions(&self) -> bool {
        self.decision_api
            .as_ref()
            .is_some_and(|decision| decision.native)
            || self.supports_endpoint_family(EndpointFamily::Decisions.as_str())
    }

    pub fn has_published_offer_component(&self) -> bool {
        self.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer
                    .components
                    .iter()
                    .any(|component| component.state == PricingState::Published)
            })
        })
    }

    pub fn has_available_offer_component(&self) -> bool {
        self.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer.components.iter().any(|component| {
                    matches!(
                        component.state,
                        PricingState::Published | PricingState::Free
                    )
                })
            })
        })
    }

    pub fn has_non_token_published_offer_component(&self) -> bool {
        self.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer.components.iter().any(|component| {
                    component.state == PricingState::Published
                        && (!is_text_token_meter(&component.meter)
                            || component.modality != PricingModalityDto::Text)
                })
            })
        })
    }

    pub(crate) fn has_non_token_published_or_free_offer_component(&self) -> bool {
        self.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer.components.iter().any(|component| {
                    matches!(
                        component.state,
                        PricingState::Published | PricingState::Free
                    ) && (!is_text_token_meter(&component.meter)
                        || component.modality != PricingModalityDto::Text)
                })
            })
        })
    }

    fn all_offer_components_not_applicable(&self) -> bool {
        self.pricing_offers.as_ref().is_some_and(|offers| {
            !offers.is_empty()
                && offers.iter().all(|offer| {
                    !offer.components.is_empty()
                        && offer
                            .components
                            .iter()
                            .all(|component| component.state == PricingState::NotApplicable)
                })
        })
    }

    pub fn pricing_is_available(&self) -> bool {
        if self.pricing_state == Some(PricingState::NotApplicable) {
            return false;
        }
        let has_offer_pricing = self.has_available_offer_component();
        match self.pricing_state {
            Some(PricingState::Free) => self.is_known_free() || has_offer_pricing,
            Some(PricingState::Published) => self.pricing.is_some() || has_offer_pricing,
            Some(PricingState::Unknown | PricingState::NotPublished) => has_offer_pricing,
            Some(PricingState::NotApplicable) => false,
            None => self.pricing.is_some() || has_offer_pricing,
        }
    }

    pub fn pricing_is_missing(&self) -> bool {
        if self.pricing_state == Some(PricingState::NotApplicable) {
            return false;
        }
        match self.pricing_offers.as_ref() {
            None => match self.pricing_state {
                Some(PricingState::Unknown | PricingState::NotPublished) => true,
                Some(PricingState::Free) => !self.is_known_free(),
                Some(PricingState::NotApplicable | PricingState::Published) => false,
                None => self.pricing.is_none(),
            },
            Some(_) => {
                if self.pricing_state == Some(PricingState::Free) {
                    if self.is_known_free() || self.all_offer_components_not_applicable() {
                        return false;
                    }
                    return !self.has_published_offer_component();
                }
                if matches!(
                    self.pricing_state,
                    Some(PricingState::Unknown | PricingState::NotPublished)
                ) {
                    return !self.has_published_offer_component();
                }
                if self.pricing_is_available() {
                    return false;
                }
                !self.all_offer_components_not_applicable()
            }
        }
    }

    pub fn has_comparable_token_pricing(&self) -> bool {
        let token_endpoint = matches!(
            self.endpoint_family,
            EndpointFamily::ChatCompletions | EndpointFamily::Responses
        );
        let text_only = self.modalities.as_ref().is_some_and(|modalities| {
            modalities.input.as_slice() == ["text"] && modalities.output.as_slice() == ["text"]
        });
        let price_state_known =
            self.pricing_state.is_none() || self.pricing_state == Some(PricingState::Published);
        let Some(pricing) = self.pricing.as_ref() else {
            return false;
        };
        if !is_iso_currency(&pricing.currency)
            || !pricing.input.is_finite()
            || pricing.input < 0.0
            || !pricing.output.is_finite()
            || pricing.output < 0.0
            || pricing.has_non_token_charges()
            || pricing
                .tiers
                .as_ref()
                .is_some_and(|tiers| !tiers.is_empty())
        {
            return false;
        }
        let offers_compatible = self.pricing_offers.as_ref().is_none_or(|offers| {
            let active_offers: Vec<&PricingOfferDto> = offers
                .iter()
                .filter(|offer| offer_has_published_or_free_component(offer))
                .collect();
            if active_offers.len() > 1 {
                return false;
            }
            active_offers.into_iter().all(|offer| {
                if offer_has_commercial_scope_restrictions(offer) {
                    return false;
                }
                offer
                    .components
                    .iter()
                    .all(|component| match component.state {
                        PricingState::Published => {
                            is_text_token_meter(&component.meter)
                                && component.modality == PricingModalityDto::Text
                                && component.credit_issuer.is_none()
                                && component.prompt_min_tokens.is_none()
                                && component.prompt_max_tokens.is_none()
                                && component
                                    .qualifiers
                                    .as_ref()
                                    .is_none_or(BillingQualifiersDto::is_empty)
                                && component.currency.as_deref() == Some(pricing.currency.as_str())
                                && !component_has_rate_conflict_with_legacy(component, pricing)
                        }
                        PricingState::Free => {
                            is_text_token_meter(&component.meter)
                                && component.modality == PricingModalityDto::Text
                                && component.credit_issuer.is_none()
                                && component.prompt_min_tokens.is_none()
                                && component.prompt_max_tokens.is_none()
                                && component
                                    .qualifiers
                                    .as_ref()
                                    .is_none_or(BillingQualifiersDto::is_empty)
                                && !component_has_rate_conflict_with_legacy(component, pricing)
                        }
                        PricingState::Unknown
                        | PricingState::NotPublished
                        | PricingState::NotApplicable => true,
                    })
            })
        });

        token_endpoint && text_only && price_state_known && offers_compatible
    }

    pub fn is_known_free(&self) -> bool {
        if self.pricing_state != Some(PricingState::Free) {
            return false;
        }
        if !self.pricing.as_ref().is_none_or(Pricing::is_free) {
            return false;
        }
        match self.pricing_offers.as_ref() {
            None => true,
            Some(offers) => {
                let mut has_verified_free_offer = false;
                for offer in offers {
                    if !offer.components.iter().all(|component| {
                        matches!(
                            component.state,
                            PricingState::Free | PricingState::NotApplicable
                        )
                    }) {
                        return false;
                    }
                    if !offer
                        .components
                        .iter()
                        .any(|component| component.state == PricingState::Free)
                    {
                        continue;
                    }
                    if !offer_is_unconditional_verified_free(offer) {
                        return false;
                    }
                    has_verified_free_offer = true;
                }
                has_verified_free_offer
            }
        }
    }

    pub fn is_known_paid(&self) -> bool {
        if self.pricing_state == Some(PricingState::NotApplicable) {
            return false;
        }
        let legacy_paid = (self.pricing_state.is_none()
            || self.pricing_state == Some(PricingState::Published))
            && self
                .pricing
                .as_ref()
                .is_some_and(|pricing| !pricing.is_free());
        legacy_paid || self.has_published_offer_component()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelStatus {
    Unknown,
    Active,
    Deprecating,
    Deprecated,
    Retired,
}

impl ModelStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Active => "active",
            Self::Deprecating => "deprecating",
            Self::Deprecated => "deprecated",
            Self::Retired => "retired",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MetadataState {
    Known,
    Unknown,
    NotApplicable,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PricingState {
    Published,
    Free,
    Unknown,
    NotPublished,
    NotApplicable,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct Modalities {
    pub input: Vec<String>,
    pub output: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ModelParameters {
    pub supported: Vec<String>,
    pub rejected: Vec<String>,
    pub deprecated_for_this_model: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct Pricing {
    pub currency: String,
    pub input: f64,
    pub output: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub cached_input: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub batch_input: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub batch_output: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub request_fee: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub search_fee: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub reasoning: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub per_image: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub per_minute: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub per_million_chars: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub per_page: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub input_audio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub input_image: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub input_video: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub output_audio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub tiers: Option<Vec<PricingTier>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub pricing_notes: Option<String>,
}

impl Pricing {
    pub fn is_free(&self) -> bool {
        let optional_rates = [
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
        ];
        self.input == 0.0
            && self.output == 0.0
            && optional_rates
                .into_iter()
                .flatten()
                .all(|price| price == 0.0)
            && self.tiers.as_ref().is_none_or(|tiers| {
                tiers.iter().all(|tier| {
                    tier.input == 0.0
                        && tier.output == 0.0
                        && tier.cached_input.is_none_or(|price| price == 0.0)
                })
            })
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
        .any(|price| price > 0.0)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SellerRoleDto {
    Creator,
    FirstPartyHost,
    ThirdPartyHost,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BillingDirectionDto {
    Input,
    Output,
    CachedRead,
    CachedWrite,
    Storage,
    Operation,
    Request,
    Credit,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PricingModalityDto {
    Text,
    Image,
    Audio,
    Video,
    Document,
    #[serde(rename = "3d")]
    #[serde(alias = "three_d")]
    ThreeD,
    Decision,
    Multimodal,
    Generic,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BillingModeDto {
    Sync,
    Batch,
    Realtime,
    Streaming,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BillingQualifiersDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub tier_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub resolution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub quality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub voice_tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub rounding_rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub plan_eligibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub minimum_billable_quantity: Option<String>,
}

impl BillingQualifiersDto {
    pub fn is_empty(&self) -> bool {
        self.region.is_none()
            && self.tier_name.is_none()
            && self.resolution.is_none()
            && self.quality.is_none()
            && self.voice_tier.is_none()
            && self.rounding_rule.is_none()
            && self.plan_eligibility.is_none()
            && self.notes.is_none()
            && self.minimum_billable_quantity.is_none()
    }
}

pub(crate) fn is_iso_currency(currency: &str) -> bool {
    currency.len() == 3 && currency.bytes().all(|byte| byte.is_ascii_uppercase())
}

pub(crate) fn offer_has_published_or_free_component(offer: &PricingOfferDto) -> bool {
    offer.components.iter().any(|component| {
        matches!(
            component.state,
            PricingState::Published | PricingState::Free
        )
    })
}

pub(crate) fn offer_has_commercial_scope_restrictions(offer: &PricingOfferDto) -> bool {
    offer.route.is_some()
        || offer.operation.is_some()
        || offer.region.is_some()
        || offer.tier_name.is_some()
        || offer.effective_from.is_some()
        || offer.effective_until.is_some()
        || !matches!(offer.billing_mode, None | Some(BillingModeDto::Sync))
        || offer.seller_role == SellerRoleDto::ThirdPartyHost
}

fn component_is_unconditional_free(component: &ChargeComponentDto) -> bool {
    component.credit_issuer.is_none()
        && component.prompt_min_tokens.is_none()
        && component.prompt_max_tokens.is_none()
        && component
            .qualifiers
            .as_ref()
            .is_none_or(BillingQualifiersDto::is_empty)
        && component
            .rate
            .as_deref()
            .is_none_or(|r| parse_exact_decimal(r).is_some_and(|(m, _)| m == 0))
}

fn offer_is_unconditional_verified_free(offer: &PricingOfferDto) -> bool {
    if offer_has_commercial_scope_restrictions(offer) {
        return false;
    }
    if offer
        .components
        .iter()
        .filter(|component| component.state == PricingState::Free)
        .any(|component| !component_is_unconditional_free(component))
    {
        return false;
    }

    let has_primary_free = offer.components.iter().any(|component| {
        component.state == PricingState::Free
            && matches!(
                component.direction,
                BillingDirectionDto::Input
                    | BillingDirectionDto::Output
                    | BillingDirectionDto::Operation
                    | BillingDirectionDto::Request
                    | BillingDirectionDto::Credit
            )
    });
    if !has_primary_free {
        return false;
    }

    let has_token_input_free = offer.components.iter().any(|component| {
        is_any_token_meter(&component.meter)
            && component.direction == BillingDirectionDto::Input
            && component.state == PricingState::Free
    });
    let has_token_input_na = offer.components.iter().any(|component| {
        is_any_token_meter(&component.meter)
            && component.direction == BillingDirectionDto::Input
            && component.state == PricingState::NotApplicable
    });
    let has_token_output_free = offer.components.iter().any(|component| {
        is_any_token_meter(&component.meter)
            && component.direction == BillingDirectionDto::Output
            && component.state == PricingState::Free
    });
    let has_token_output_na = offer.components.iter().any(|component| {
        is_any_token_meter(&component.meter)
            && component.direction == BillingDirectionDto::Output
            && component.state == PricingState::NotApplicable
    });

    if has_token_input_free && !(has_token_output_free || has_token_output_na) {
        return false;
    }
    if has_token_output_free && !(has_token_input_free || has_token_input_na) {
        return false;
    }

    true
}

pub(crate) fn component_has_rate_conflict_with_legacy(
    component: &ChargeComponentDto,
    pricing: &Pricing,
) -> bool {
    let legacy_rate = match component.meter.as_str() {
        "input_tokens" => pricing.input,
        "output_tokens" => pricing.output,
        _ => return false,
    };

    match component.state {
        PricingState::Published => {
            component.unit != "tokens"
                || !published_token_rate_matches_legacy(component, legacy_rate)
        }
        PricingState::Free => !legacy_rate.is_finite() || legacy_rate != 0.0,
        PricingState::Unknown | PricingState::NotPublished | PricingState::NotApplicable => false,
    }
}

fn published_token_rate_matches_legacy(
    component: &ChargeComponentDto,
    legacy_per_million: f64,
) -> bool {
    if component.denominator == 0 {
        return false;
    }
    let Some(rate_str) = component.rate.as_deref() else {
        return false;
    };
    let Some(offer_dec) = parse_exact_decimal(rate_str) else {
        return false;
    };
    let Some(legacy_dec) = exact_decimal_from_f64(legacy_per_million) else {
        return false;
    };
    decimals_equal_rescaled(
        offer_dec,
        legacy_dec,
        1_000_000,
        u128::from(component.denominator),
    )
    .unwrap_or(false)
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

fn normalize_decimal(mut mantissa: u128, mut scale: u8) -> (u128, u8) {
    if mantissa == 0 {
        return (0, 0);
    }
    while scale > 0 && mantissa.is_multiple_of(10) {
        mantissa /= 10;
        scale -= 1;
    }
    (mantissa, scale)
}

fn rescale_decimal_pow10(mantissa: u128, scale: u8, exp10: i32) -> Option<(u128, u8)> {
    let (norm_m, norm_s) = normalize_decimal(mantissa, scale);
    if norm_m == 0 {
        return Some((0, 0));
    }
    let net_scale = i32::from(norm_s).checked_sub(exp10)?;
    if net_scale >= 0 {
        let s = u8::try_from(net_scale).ok()?;
        Some(normalize_decimal(norm_m, s))
    } else {
        let shift = u32::try_from(-net_scale).ok()?;
        let factor = 10u128.checked_pow(shift)?;
        let m = norm_m.checked_mul(factor)?;
        Some((m, 0))
    }
}

fn parse_exact_decimal(input: &str) -> Option<(u128, u8)> {
    if input.is_empty() {
        return None;
    }
    let (significand, exp) = match input.find(['e', 'E']) {
        Some(idx) => {
            let exp_str = &input[idx + 1..];
            if exp_str.is_empty() || exp_str.bytes().any(|b| b.is_ascii_whitespace()) {
                return None;
            }
            let parsed_exp = exp_str.parse::<i32>().ok()?;
            (&input[..idx], parsed_exp)
        }
        None => (input, 0),
    };
    let (int_part, mut frac_part) = match significand.find('.') {
        Some(dot_idx) => {
            let frac = &significand[dot_idx + 1..];
            if frac.is_empty() || frac.contains('.') {
                return None;
            }
            (&significand[..dot_idx], frac)
        }
        None => (significand, ""),
    };
    if int_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let int_trimmed = int_part.trim_start_matches('0');
    if frac_part.len() > usize::from(u8::MAX) || int_trimmed.len() + frac_part.len() > 38 {
        frac_part = frac_part.trim_end_matches('0');
    }
    let scale = u8::try_from(frac_part.len()).ok()?;
    let mut mantissa: u128 = 0;
    for b in int_trimmed.bytes().chain(frac_part.bytes()) {
        let digit = u128::from(b - b'0');
        mantissa = mantissa.checked_mul(10)?.checked_add(digit)?;
    }
    let (norm_m, norm_s) = normalize_decimal(mantissa, scale);
    if exp == 0 {
        Some((norm_m, norm_s))
    } else {
        rescale_decimal_pow10(norm_m, norm_s, exp)
    }
}

fn exact_decimal_from_f64(value: f64) -> Option<(u128, u8)> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    if value == 0.0 {
        return Some((0, 0));
    }
    parse_exact_decimal(&value.to_string())
}

fn decimals_equal_rescaled(
    (m1, s1): (u128, u8),
    (m2, s2): (u128, u8),
    mul_num: u128,
    mul_den: u128,
) -> Option<bool> {
    if mul_den == 0 {
        return None;
    }
    let (m1, s1) = normalize_decimal(m1, s1);
    let (m2, s2) = normalize_decimal(m2, s2);
    if m1 == 0 || mul_num == 0 {
        return Some(m2 == 0);
    }
    if m2 == 0 {
        return Some(false);
    }
    let g = gcd_u128(mul_num, mul_den);
    let num = mul_num / g;
    let den = mul_den / g;
    let lhs = m1.checked_mul(num)?;
    let rhs = m2.checked_mul(den)?;
    match s1.cmp(&s2) {
        std::cmp::Ordering::Equal => Some(lhs == rhs),
        std::cmp::Ordering::Greater => {
            let diff = u32::from(s1 - s2);
            if diff >= 39 {
                return Some(false);
            }
            match 10u128.checked_pow(diff).and_then(|p| rhs.checked_mul(p)) {
                Some(scaled_rhs) => Some(lhs == scaled_rhs),
                None => Some(false),
            }
        }
        std::cmp::Ordering::Less => {
            let diff = u32::from(s2 - s1);
            if diff >= 39 {
                return Some(false);
            }
            match 10u128.checked_pow(diff).and_then(|p| lhs.checked_mul(p)) {
                Some(scaled_lhs) => Some(scaled_lhs == rhs),
                None => Some(false),
            }
        }
    }
}

fn is_text_token_meter(meter: &str) -> bool {
    matches!(
        meter,
        "token"
            | "input_tokens"
            | "output_tokens"
            | "cached_input_tokens"
            | "cached_output_tokens"
            | "cache_write_tokens"
            | "batch_input_tokens"
            | "batch_output_tokens"
            | "reasoning_tokens"
    )
}

fn is_any_token_meter(meter: &str) -> bool {
    is_text_token_meter(meter)
        || meter.starts_with("multimodal_input_tokens_")
        || meter.starts_with("multimodal_output_tokens_")
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct PricingOfferDto {
    pub seller_id: String,
    pub seller_role: SellerRoleDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub operation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub tier_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub billing_mode: Option<BillingModeDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub effective_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub effective_until: Option<String>,
    pub components: Vec<ChargeComponentDto>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct ChargeComponentDto {
    pub meter: String,
    pub direction: BillingDirectionDto,
    pub modality: PricingModalityDto,
    pub state: PricingState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub rate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub credit_issuer: Option<String>,
    pub denominator: u64,
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub prompt_min_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub prompt_max_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub qualifiers: Option<BillingQualifiersDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub confidence: Option<Confidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub last_verified: Option<String>,
}

/// A single prompt-length pricing tier (see `Pricing::tiers`).
#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct PricingTier {
    /// Inclusive upper bound (tokens) of this tier's prompt length; `None` for the unbounded top tier.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub max_prompt_tokens: Option<u64>,
    pub input: f64,
    pub output: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub cached_input: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Official,
    Inferred,
    Community,
    Unknown,
}

impl Confidence {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Official => "official",
            Self::Inferred => "inferred",
            Self::Community => "community",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EndpointFamily {
    Unknown,
    ChatCompletions,
    Responses,
    Custom,
    Agent,
    Search,
    Embeddings,
    Reranking,
    ImageGeneration,
    Speech,
    Transcription,
    VideoGeneration,
    Realtime,
    Ocr,
    MusicGeneration,
    MeshGeneration,
    Decisions,
}

impl EndpointFamily {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::ChatCompletions => "chat_completions",
            Self::Responses => "responses",
            Self::Custom => "custom",
            Self::Agent => "agent",
            Self::Search => "search",
            Self::Embeddings => "embeddings",
            Self::Reranking => "reranking",
            Self::ImageGeneration => "image_generation",
            Self::Speech => "speech",
            Self::Transcription => "transcription",
            Self::VideoGeneration => "video_generation",
            Self::Realtime => "realtime",
            Self::Ocr => "ocr",
            Self::MusicGeneration => "music_generation",
            Self::MeshGeneration => "mesh_generation",
            Self::Decisions => "decisions",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecisionAvailability {
    HostedApi,
    OpenWeight,
    HostedAndOpenWeight,
    Preview,
    Deprecated,
    Retired,
    Unavailable,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct DecisionApi {
    pub native: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub native_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub availability: Option<DecisionAvailability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub primitives: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub supported_input_modalities: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub max_questions_per_request: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub probabilities_supported: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub confidence_semantics: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub base_model_lineage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub sources: Option<Vec<Source>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReplacementAbsenceReason {
    ProviderDiscontinued,
    NoDirectSuccessor,
    NoDocumentedSuccessor,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct ReplacementAbsence {
    pub reason_code: ReplacementAbsenceReason,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub effective_date: Option<String>,
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct Source {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub last_verified: Option<String>,
}

#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
pub struct ModelPriceStat {
    pub model_id: String,
    pub provider: String,
    pub price: f64,
}

#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
pub struct CatalogStats {
    pub total_models: usize,
    pub total_providers: usize,
    pub models_by_status: std::collections::HashMap<String, usize>,
    pub models_by_provider: std::collections::HashMap<String, usize>,
    pub models_by_endpoint_family: std::collections::HashMap<String, usize>,
    pub models_by_input_modality: std::collections::HashMap<String, usize>,
    pub models_by_output_modality: std::collections::HashMap<String, usize>,
    pub models_by_confidence: std::collections::HashMap<String, usize>,
    pub free_models: usize,
    pub decision_models: usize,
    pub models_without_pricing: usize,
    pub cheapest_input: Option<ModelPriceStat>,
    pub most_expensive_input: Option<ModelPriceStat>,
    pub cheapest_output: Option<ModelPriceStat>,
    pub most_expensive_output: Option<ModelPriceStat>,
    pub last_updated: String,
}

#[cfg(test)]
mod tests {
    use super::Model;

    #[test]
    fn legacy_catalog_model_keeps_known_api_values() {
        let model: Model =
            serde_saphyr::from_str(include_str!("../../models/openai/gpt-4o.yaml")).unwrap();
        let api_value = serde_json::to_value(model).unwrap();

        assert_eq!(api_value["context_window"], 128000);
        assert_eq!(api_value["max_output_tokens"], 16384);
        assert_eq!(api_value["status"], "active");
        assert!(api_value["modalities"].is_object());
    }

    #[test]
    fn unknown_metadata_remains_explicit_in_api_json() {
        let model: Model = serde_saphyr::from_str(
            r#"
id: candidate
provider: example
display_name: Candidate
status: unknown
context_window: null
context_window_state: unknown
max_output_tokens: null
max_output_tokens_state: unknown
modalities: null
modalities_state: unknown
capabilities: {}
capabilities_state: unknown
parameters:
  supported: []
  rejected: []
  deprecated_for_this_model: []
parameters_state: unknown
pricing: null
pricing_state: unknown
last_verified: null
confidence: unknown
endpoint_family: unknown
sources:
  - url: https://example.com/models
"#,
        )
        .unwrap();
        let api_value = serde_json::to_value(model).unwrap();

        assert_eq!(api_value["status"], "unknown");
        assert!(api_value.get("context_window").is_none());
        assert_eq!(api_value["context_window_state"], "unknown");
        assert!(api_value.get("modalities").is_none());
        assert_eq!(api_value["modalities_state"], "unknown");
        assert!(api_value.get("pricing").is_none());
        assert_eq!(api_value["pricing_state"], "unknown");
        assert!(api_value.get("last_verified").is_none());
        assert!(api_value["sources"][0].get("last_verified").is_none());
    }
}

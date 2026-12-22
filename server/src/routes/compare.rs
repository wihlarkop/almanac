use crate::{
    catalog::{
        BillingModeDto, EndpointFamily, Model, Pricing, PricingOfferDto, PricingState,
        SellerRoleDto, component_has_rate_conflict_with_legacy, is_iso_currency,
        offer_has_commercial_scope_restrictions, offer_has_published_or_free_component,
    },
    error::ApiError,
    request::RequestContext,
    response::ApiResponse,
    state::CatalogSnapshot,
};
use axum::{
    Extension,
    extract::{Query, rejection::QueryRejection},
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

#[derive(Deserialize, utoipa::IntoParams)]
pub struct CompareQuery {
    /// Comma-separated canonical provider/id pairs, 2 to 5 distinct models, at most 1024 bytes (e.g. openai/gpt-4o,anthropic/claude-opus-4-7); aliases and unqualified ids are rejected or not found
    #[param(example = "openai/gpt-4o,anthropic/claude-opus-4-7")]
    models: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CompareResponse {
    models: Vec<Model>,
    summary: CompareSummary,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CompareSummary {
    /// Largest known context window; models with unknown values are ignored
    max_context_window: Option<u64>,
    /// Largest known output limit; models with unknown values are ignored
    max_output_tokens: Option<u64>,
    /// Null unless every compared model has comparable token pricing
    cheapest_input: Option<CheapestModel>,
    /// Null unless every compared model has comparable token pricing
    cheapest_output: Option<CheapestOutputModel>,
    pricing_breakdown: Vec<PricingBreakdownEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    /// Present only when token prices cannot be ranked
    comparability_note: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CheapestModel {
    model_id: String,
    provider: String,
    input_price: f64,
    currency: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CheapestOutputModel {
    model_id: String,
    provider: String,
    output_price: f64,
    currency: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PricingBreakdownEntry {
    model_id: String,
    provider: String,
    currency: Option<String>,
    input: Option<f64>,
    output: Option<f64>,
    cached_input: Option<f64>,
    batch_input: Option<f64>,
    batch_output: Option<f64>,
    request_fee: Option<f64>,
    search_fee: Option<f64>,
    reasoning: Option<f64>,
    per_image: Option<f64>,
    per_second: Option<f64>,
    per_minute: Option<f64>,
    per_million_chars: Option<f64>,
    per_page: Option<f64>,
    /// Always null; no cross-unit cost estimate is computed
    comparable_cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pricing_state: Option<PricingState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    unpriced_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pricing_offers: Option<Vec<PricingOfferDto>>,
}

#[utoipa::path(
    get,
    path = "/api/v1/compare",
    tag = "Catalog",
    operation_id = "compare_models",
    summary = "Compare models",
    description = "Side-by-side comparison of 2 to 5 distinct provider-qualified models with pricing breakdown. Token prices are ranked only when currency, billing basis and units are comparable; otherwise cheapest_input and cheapest_output are null and comparability_note explains why. Null price fields mean not available, not free.",
    params(CompareQuery),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Model comparison",
            body = ApiResponse<CompareResponse>,
            examples(
                ("comparison" = (
                    summary = "Compare two models",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "models": [
                                {
                                    "id": "gpt-4o",
                                    "provider": "openai",
                                    "display_name": "GPT-4o",
                                    "status": "active",
                                    "context_window": 128000,
                                    "max_output_tokens": 16384,
                                    "modalities": { "input": ["text", "image"], "output": ["text"] },
                                    "capabilities": { "tools": true, "vision": true },
                                    "parameters": { "supported": ["temperature"], "rejected": [], "deprecated_for_this_model": [] },
                                    "pricing": { "currency": "USD", "input": 2.5, "output": 10.0 },
                                    "last_verified": "2026-05-02",
                                    "confidence": "official",
                                    "endpoint_family": "responses",
                                    "sources": []
                                }
                            ],
                            "summary": {
                                "max_context_window": 128000,
                                "max_output_tokens": 16384,
                                "cheapest_input": { "model_id": "gpt-4o", "provider": "openai", "input_price": 2.5, "currency": "USD" },
                                "cheapest_output": { "model_id": "gpt-4o", "provider": "openai", "output_price": 10.0, "currency": "USD" },
                                "pricing_breakdown": [
                                    {
                                        "model_id": "gpt-4o",
                                        "provider": "openai",
                                        "currency": "USD",
                                        "input": 2.5,
                                        "output": 10.0,
                                        "cached_input": null,
                                        "batch_input": null,
                                        "batch_output": null,
                                        "request_fee": null,
                                        "search_fee": null,
                                        "reasoning": null,
                                        "per_image": null,
                                        "per_second": null,
                                        "per_minute": null,
                                        "per_million_chars": null,
                                        "per_page": null,
                                        "comparable_cost": null
                                    }
                                ]
                            }
                        },
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (
            status = 400,
            description = "Invalid compare query",
            body = ApiResponse<crate::response::EmptyData>,
            examples(
                ("error" = (
                    summary = "Bad request",
                    value = json!({
                        "success": false,
                        "message": "models must use provider/id references",
                        "data": null,
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": { "code": "BAD_REQUEST" }
                    })
                ))
            )
        ),
        (
            status = 404,
            description = "Model not found",
            body = ApiResponse<crate::response::EmptyData>,
            examples(
                ("error" = (
                    summary = "Model not found",
                    value = json!({
                        "success": false,
                        "message": "model not found",
                        "data": null,
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": { "code": "MODEL_NOT_FOUND", "details": { "provider": "openai", "id": "gpt-99" } }
                    })
                ))
            )
        ),
        (status = 304, description = "This comparison representation matches the supplied ETag")
    )
)]
pub async fn compare(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    query: Result<Query<CompareQuery>, QueryRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Query(query) = query.map_err(|error| ApiError::BadRequest {
        message: error.body_text(),
    })?;

    if query.models.len() > 1024 {
        return Err(ApiError::BadRequest {
            message: "models query exceeds the maximum length of 1024 characters".to_string(),
        });
    }

    let refs = parse_model_refs(&query.models)?;
    if refs.len() < 2 {
        return Err(ApiError::BadRequest {
            message: "compare requires at least two unique models".to_string(),
        });
    }
    if refs.len() > 5 {
        return Err(ApiError::BadRequest {
            message: "compare supports at most five unique models".to_string(),
        });
    }

    let state = state.state.as_ref();

    let mut models = Vec::with_capacity(refs.len());
    for (provider, id) in refs {
        let model = state
            .models_by_provider_id
            .get(&(provider.clone(), id.clone()))
            .and_then(|index| state.models.get(*index))
            .cloned()
            .ok_or(ApiError::ModelNotFound { provider, id })?;
        models.push(model);
    }

    let comparable_token_set = has_comparable_token_set(&models);
    let summary = CompareSummary {
        max_context_window: models.iter().filter_map(|model| model.context_window).max(),
        max_output_tokens: models
            .iter()
            .filter_map(|model| model.max_output_tokens)
            .max(),
        cheapest_input: if comparable_token_set {
            models
                .iter()
                .filter(|model| model.has_comparable_token_pricing())
                .filter_map(|model| model.pricing.as_ref().map(|pricing| (model, pricing)))
                .min_by(|(_, left), (_, right)| left.input.total_cmp(&right.input))
                .map(|(model, pricing)| CheapestModel {
                    model_id: model.id.clone(),
                    provider: model.provider.clone(),
                    input_price: pricing.input,
                    currency: pricing.currency.clone(),
                })
        } else {
            None
        },
        cheapest_output: if comparable_token_set {
            models
                .iter()
                .filter(|model| model.has_comparable_token_pricing())
                .filter_map(|model| model.pricing.as_ref().map(|pricing| (model, pricing)))
                .min_by(|(_, left), (_, right)| left.output.total_cmp(&right.output))
                .map(|(model, pricing)| CheapestOutputModel {
                    model_id: model.id.clone(),
                    provider: model.provider.clone(),
                    output_price: pricing.output,
                    currency: pricing.currency.clone(),
                })
        } else {
            None
        },
        pricing_breakdown: build_pricing_breakdown(&models),
        comparability_note: if comparable_token_set {
            None
        } else {
            comparability_note(&models)
        },
    };

    Ok(Json(ApiResponse::ok_with_context(
        CompareResponse { models, summary },
        &context,
    ))
    .into_response())
}

fn effective_offer_basis(model: &Model) -> (SellerRoleDto, BillingModeDto) {
    model
        .pricing_offers
        .as_ref()
        .and_then(|offers| {
            offers
                .iter()
                .find(|offer| offer_has_published_or_free_component(offer))
        })
        .map(|offer| {
            (
                offer.seller_role,
                offer.billing_mode.unwrap_or(BillingModeDto::Sync),
            )
        })
        .unwrap_or((SellerRoleDto::Creator, BillingModeDto::Sync))
}

fn consistent_commercial_offer_basis(models: &[Model]) -> bool {
    let mut bases = models.iter().map(effective_offer_basis);
    let Some(first) = bases.next() else {
        return false;
    };
    bases.all(|basis| basis == first)
}

fn has_comparable_token_set(models: &[Model]) -> bool {
    if models.is_empty() || !models.iter().all(Model::has_comparable_token_pricing) {
        return false;
    }
    let mut currencies = models.iter().filter_map(|model| {
        model
            .pricing
            .as_ref()
            .map(|pricing| pricing.currency.as_str())
    });
    let Some(first_currency) = currencies.next() else {
        return false;
    };
    currencies.all(|currency| currency == first_currency)
        && consistent_commercial_offer_basis(models)
}

fn comparability_note(models: &[Model]) -> Option<String> {
    if has_comparable_token_set(models) {
        return None;
    }

    let mut reasons: Vec<&'static str> = Vec::new();

    let has_prompt_tiers = models.iter().any(|model| {
        model.pricing.as_ref().is_some_and(|pricing| {
            pricing
                .tiers
                .as_ref()
                .is_some_and(|tiers| !tiers.is_empty())
        }) || model.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer_has_published_or_free_component(offer)
                    && offer.components.iter().any(|component| {
                        matches!(
                            component.state,
                            PricingState::Published | PricingState::Free
                        ) && (component.prompt_min_tokens.is_some()
                            || component.prompt_max_tokens.is_some())
                    })
            })
        })
    });
    if has_prompt_tiers {
        reasons.push("prompt-length pricing tiers");
    }

    let has_commercial_scope_or_qualifiers = models.iter().any(|model| {
        model.pricing_offers.as_ref().is_some_and(|offers| {
            let active_offers: Vec<_> = offers
                .iter()
                .filter(|offer| offer_has_published_or_free_component(offer))
                .collect();
            active_offers.len() > 1
                || active_offers.iter().any(|offer| {
                    offer_has_commercial_scope_restrictions(offer)
                        || offer.components.iter().any(|component| {
                            matches!(
                                component.state,
                                PricingState::Published | PricingState::Free
                            ) && component.qualifiers.as_ref().is_some_and(|q| !q.is_empty())
                        })
                })
        })
    }) || !consistent_commercial_offer_basis(models);
    if has_commercial_scope_or_qualifiers {
        reasons.push("billing qualifiers, modes, sellers, routes, regions, or effective periods");
    }

    let has_conflicting_legacy_and_typed = models.iter().any(|model| {
        let Some(pricing) = model.pricing.as_ref() else {
            return false;
        };
        model.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer_has_published_or_free_component(offer)
                    && offer.components.iter().any(|component| {
                        component_has_rate_conflict_with_legacy(component, pricing)
                            || (component.state == PricingState::Published
                                && component.credit_issuer.is_none()
                                && component.currency.is_none())
                    })
            })
        })
    });
    if has_conflicting_legacy_and_typed {
        reasons.push("conflicting legacy and typed prices");
    }

    let has_missing_or_unpriced = models.iter().any(|model| {
        model.pricing_is_missing()
            || matches!(
                model.pricing_state,
                Some(PricingState::Unknown | PricingState::NotPublished)
            )
            || (model.pricing.is_none() && !model.is_known_free() && !model.pricing_is_available())
    });
    if has_missing_or_unpriced {
        reasons.push("unknown or unpublished pricing");
    }

    let has_non_token_or_multimodal = models.iter().any(|model| {
        let token_endpoint = matches!(
            model.endpoint_family,
            EndpointFamily::ChatCompletions | EndpointFamily::Responses
        );
        let text_only = model.modalities.as_ref().is_some_and(|modalities| {
            modalities.input.as_slice() == ["text"] && modalities.output.as_slice() == ["text"]
        });
        let has_non_token_pricing = model
            .pricing
            .as_ref()
            .is_some_and(Pricing::has_non_token_charges);
        let has_non_token_offers = model.has_non_token_published_or_free_offer_component();
        let has_credit_offers = model.pricing_offers.as_ref().is_some_and(|offers| {
            offers.iter().any(|offer| {
                offer.components.iter().any(|component| {
                    matches!(
                        component.state,
                        PricingState::Published | PricingState::Free
                    ) && component.credit_issuer.is_some()
                })
            })
        });
        !token_endpoint
            || !text_only
            || has_non_token_pricing
            || has_non_token_offers
            || has_credit_offers
    });
    if has_non_token_or_multimodal {
        reasons.push("non-token modalities or charges");
    }

    let mut currencies: HashSet<&str> = models
        .iter()
        .filter(|model| {
            !model.is_known_free()
                && !matches!(
                    model.pricing_state,
                    Some(PricingState::Free | PricingState::NotApplicable)
                )
        })
        .filter_map(|model| {
            model
                .pricing
                .as_ref()
                .map(|pricing| pricing.currency.as_str())
                .filter(|currency| is_iso_currency(currency))
        })
        .collect();
    for model in models {
        if let Some(offers) = &model.pricing_offers {
            for offer in offers {
                for component in &offer.components {
                    if component.state == PricingState::Published
                        && let Some(currency) = component.currency.as_deref()
                        && is_iso_currency(currency)
                    {
                        currencies.insert(currency);
                    }
                }
            }
        }
    }
    if currencies.len() > 1 {
        reasons.push("mixed currencies");
    }

    let has_free_or_not_applicable = models.iter().any(|model| {
        model.is_known_free()
            || matches!(
                model.pricing_state,
                Some(PricingState::Free | PricingState::NotApplicable)
            )
    });
    if has_free_or_not_applicable {
        reasons.push("free or inapplicable token pricing");
    }

    if reasons.is_empty() {
        reasons.push("non-comparable pricing terms");
    }

    Some(format!(
        "Models cannot be ranked by token price: {}.",
        reasons.join("; ")
    ))
}

fn comparable_cost(pricing: &crate::catalog::Pricing) -> Option<f64> {
    // No cross-unit estimate is valid without a typed workload and unit contract.
    let _ = pricing;
    None
}

fn build_pricing_breakdown(models: &[crate::catalog::Model]) -> Vec<PricingBreakdownEntry> {
    models
        .iter()
        .map(|model| {
            let no_price = || PricingBreakdownEntry {
                model_id: model.id.clone(),
                provider: model.provider.clone(),
                currency: None,
                input: None,
                output: None,
                cached_input: None,
                batch_input: None,
                batch_output: None,
                request_fee: None,
                search_fee: None,
                reasoning: None,
                per_image: None,
                per_second: None,
                per_minute: None,
                per_million_chars: None,
                per_page: None,
                comparable_cost: None,
                pricing_state: model.pricing_state.clone(),
                unpriced_reason: model.unpriced_reason.clone(),
                pricing_offers: model.pricing_offers.clone(),
            };
            if !model.pricing_is_available() {
                return no_price();
            }
            match &model.pricing {
                None => no_price(),
                Some(p) => PricingBreakdownEntry {
                    model_id: model.id.clone(),
                    provider: model.provider.clone(),
                    currency: Some(p.currency.clone()),
                    input: Some(p.input),
                    output: Some(p.output),
                    cached_input: p.cached_input,
                    batch_input: p.batch_input,
                    batch_output: p.batch_output,
                    request_fee: p.request_fee,
                    search_fee: p.search_fee,
                    reasoning: p.reasoning,
                    per_image: p.per_image,
                    per_second: p.per_second,
                    per_minute: p.per_minute,
                    per_million_chars: p.per_million_chars,
                    per_page: p.per_page,
                    comparable_cost: comparable_cost(p),
                    pricing_state: model.pricing_state.clone(),
                    unpriced_reason: model.unpriced_reason.clone(),
                    pricing_offers: model.pricing_offers.clone(),
                },
            }
        })
        .collect()
}

fn parse_model_refs(raw: &str) -> Result<Vec<(String, String)>, ApiError> {
    let mut seen = HashSet::new();
    let mut refs = Vec::new();

    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }

        let Some((provider, id)) = part.split_once('/') else {
            return Err(ApiError::BadRequest {
                message: "models must use provider/id references".to_string(),
            });
        };
        let provider = provider.trim();
        let id = id.trim();
        if provider.is_empty() || id.is_empty() {
            return Err(ApiError::BadRequest {
                message: "models must use provider/id references".to_string(),
            });
        }

        let key = (provider.to_string(), id.to_string());
        if seen.insert(key.clone()) {
            refs.push(key);
        }
    }

    Ok(refs)
}

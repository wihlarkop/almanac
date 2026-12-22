use crate::{
    catalog::Model, error::ApiError, fuzzy, request::RequestContext, response::ApiResponse,
    state::CatalogSnapshot,
};
use axum::{
    Extension,
    extract::{Query, rejection::QueryRejection},
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, sync::Arc};

use super::models::{
    ModelFilter, clamp_limit, model_matches_filter_with_query, sort_model_refs,
    validate_model_filter,
};

const DEFAULT_LIMIT: usize = 20;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct SearchQuery {
    /// Fuzzy search query matched against model id, display name, and aliases; at most 256 characters; blank or absent returns the filtered list without scores
    #[param(example = "gpt")]
    q: Option<String>,
    /// Filter by provider id; comma-separated values match any of them
    #[param(example = "openai")]
    provider: Option<String>,
    /// Filter by lifecycle status: active, deprecating, deprecated, retired, unknown
    #[param(example = "active")]
    status: Option<String>,
    /// Filter by capability key (comma-separated, e.g. vision,tools)
    #[param(example = "vision")]
    capability: Option<String>,
    /// Page size; default 20, values above 100 are capped, zero uses the default
    #[param(example = 5)]
    limit: Option<usize>,
    /// Number of results to skip; values above 100000 are rejected
    #[param(example = 0)]
    offset: Option<usize>,
    /// Sort field when q is absent: provider, id, status, context_window, max_output_tokens, input_price, output_price; unknown fields fall back to provider/ID ordering
    #[param(example = "context_window")]
    sort: Option<String>,
    /// Sort direction when q is absent; unrecognized values use ascending order
    #[param(example = "desc")]
    order: Option<String>,
    /// Filter by required input modality (e.g. image, audio)
    #[param(example = "image")]
    modality_input: Option<String>,
    /// Filter by required output modality
    #[param(example = "text")]
    modality_output: Option<String>,
    /// Minimum context window size in tokens
    #[param(example = 100000)]
    min_context: Option<u64>,
    /// Maximum input price per million tokens in USD
    #[param(example = 1.0)]
    max_input_price: Option<f64>,
    /// Maximum output price per million tokens in USD
    #[param(example = 5.0)]
    max_output_price: Option<f64>,
    /// Filter by pricing availability: available, unavailable, free, paid
    #[param(example = "paid")]
    pricing: Option<String>,
    /// Filter by endpoint family (e.g. chat_completions, responses, decisions)
    #[param(example = "chat_completions")]
    endpoint_family: Option<String>,
    /// Filter to native Decision API / System One models (true) or non-decision models (false)
    #[param(example = true)]
    decision: Option<bool>,
}

impl SearchQuery {
    fn q(&self) -> Option<&str> {
        non_empty(self.q.as_deref())
    }

    fn filter(&self) -> ModelFilter {
        ModelFilter {
            provider: self.provider.clone(),
            status: self.status.clone(),
            capability: self.capability.clone(),
            limit: self.limit,
            offset: self.offset,
            sort: self.sort.clone(),
            order: self.order.clone(),
            modality_input: self.modality_input.clone(),
            modality_output: self.modality_output.clone(),
            min_context: self.min_context,
            max_input_price: self.max_input_price,
            max_output_price: self.max_output_price,
            pricing: self.pricing.clone(),
            endpoint_family: self.endpoint_family.clone(),
            decision: self.decision,
            query: None,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SearchResult {
    model: Model,
    score: Option<f64>,
    matched: Option<String>,
    match_type: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/search",
    tag = "Discovery",
    operation_id = "search_models",
    summary = "Search models",
    description = "Fuzzy and filter search returning ranked results with match metadata. Accepts the same filters as the model list; relevance order takes precedence over sort and order when q is set.",
    params(SearchQuery),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Search model catalog",
            body = ApiResponse<Vec<SearchResult>>,
            examples(
                ("alias" = (
                    summary = "Alias search",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": [
                            {
                                "model": {
                                    "id": "claude-opus-4-7",
                                    "provider": "anthropic",
                                    "display_name": "Claude Opus 4.7",
                                    "status": "active",
                                    "context_window": 200000,
                                    "max_output_tokens": 128000,
                                    "modalities": { "input": ["text", "image"], "output": ["text"] },
                                    "capabilities": { "tools": true, "vision": true },
                                    "parameters": { "supported": ["temperature"], "rejected": [], "deprecated_for_this_model": [] },
                                    "pricing": { "currency": "USD", "input": 5.0, "output": 25.0 },
                                    "last_verified": "2026-05-02",
                                    "confidence": "official",
                                    "endpoint_family": "custom",
                                    "sources": []
                                },
                                "score": 1.0,
                                "matched": "claude-opus-4",
                                "match_type": "alias"
                            }
                        ],
                        "meta": {
                            "limit": 20,
                            "offset": 0,
                            "total_data": 1,
                            "timestamp": "2026-05-03T00:00:00Z"
                        },
                        "error": null
                    })
                ))
            )
        ),
        (
            status = 400,
            description = "Invalid search query",
            body = ApiResponse<crate::response::EmptyData>,
            examples(
                ("error" = (
                    summary = "Bad request",
                    value = json!({
                        "success": false,
                        "message": "Failed to deserialize query string: invalid digit found in string",
                        "data": null,
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": { "code": "BAD_REQUEST" }
                    })
                ))
            )
        ),
        (status = 304, description = "This search representation matches the supplied ETag")
    )
)]
pub async fn search(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    query: Result<Query<SearchQuery>, QueryRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Query(query) = query.map_err(|error| ApiError::BadRequest {
        message: error.body_text(),
    })?;
    let q = query.q().map(str::to_string);
    if q.as_ref().is_some_and(|q| q.chars().count() > 256) {
        return Err(ApiError::BadRequest {
            message: "query exceeds 256 characters".to_string(),
        });
    }
    if query.offset.is_some_and(|offset| offset > 100_000) {
        return Err(ApiError::BadRequest {
            message: "offset exceeds 100000".to_string(),
        });
    }
    let filter = query.filter();
    validate_model_filter(&filter).map_err(|message| ApiError::BadRequest { message })?;
    let state = state.state.as_ref();

    let (data, total, offset, limit) = if let Some(q) = q.as_deref() {
        let mut results = Vec::new();
        for model in state
            .models
            .iter()
            .filter(|model| model_matches_filter_with_query(model, &filter, None))
        {
            let Some(candidate) = fuzzy::best_model_suggestion(state, model, q, 0.7) else {
                continue;
            };
            results.push(SearchCandidate {
                model,
                score: (candidate.score * 1000.0).round() / 1000.0,
                matched: candidate.matched,
                match_type: match_type_name(candidate.match_type),
            });
        }

        results.sort_by(|left, right| {
            match_rank(left, q)
                .cmp(&match_rank(right, q))
                .then_with(|| {
                    right
                        .score
                        .partial_cmp(&left.score)
                        .unwrap_or(Ordering::Equal)
                })
                .then_with(|| left.model.provider.cmp(&right.model.provider))
                .then_with(|| left.model.id.cmp(&right.model.id))
        });

        let total = results.len();
        let offset = filter.offset().unwrap_or(0).min(total);
        let limit = filter.limit().map(clamp_limit).unwrap_or(DEFAULT_LIMIT);
        let data: Vec<SearchResult> = results
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|candidate| SearchResult {
                model: candidate.model.clone(),
                score: Some(candidate.score),
                matched: Some(candidate.matched),
                match_type: Some(candidate.match_type.to_string()),
            })
            .collect();
        (data, total, offset, limit)
    } else {
        let mut models: Vec<&Model> = state
            .models
            .iter()
            .filter(|model| model_matches_filter_with_query(model, &filter, None))
            .collect();
        sort_model_refs(&mut models, filter.sort(), filter.order());

        let total = models.len();
        let offset = filter.offset().unwrap_or(0).min(total);
        let limit = filter.limit().map(clamp_limit).unwrap_or(DEFAULT_LIMIT);
        let data: Vec<SearchResult> = models
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|model| SearchResult {
                model: model.clone(),
                score: None,
                matched: None,
                match_type: None,
            })
            .collect();
        (data, total, offset, limit)
    };

    Ok(Json(ApiResponse::paginated_with_context(
        data, limit, offset, total, &context,
    ))
    .into_response())
}

struct SearchCandidate<'a> {
    model: &'a Model,
    score: f64,
    matched: String,
    match_type: &'static str,
}

fn match_rank(result: &SearchCandidate<'_>, query: &str) -> u8 {
    match result.match_type {
        "id" if result.matched.eq_ignore_ascii_case(query) => 0,
        "alias" if result.matched.eq_ignore_ascii_case(query) => 1,
        "display_name" if result.matched.eq_ignore_ascii_case(query) => 2,
        _ => 3,
    }
}

fn match_type_name(match_type: fuzzy::MatchType) -> &'static str {
    match match_type {
        fuzzy::MatchType::Id => "id",
        fuzzy::MatchType::Alias => "alias",
        fuzzy::MatchType::DisplayName => "display_name",
    }
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.and_then(|value| {
        let value = value.trim();
        if value.is_empty() { None } else { Some(value) }
    })
}

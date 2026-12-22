use crate::{
    error::ApiError, fuzzy, request::RequestContext, response::ApiResponse, state::CatalogSnapshot,
};
use axum::{
    Extension,
    extract::{Query, rejection::QueryRejection},
    response::Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct SuggestQuery {
    /// Required fuzzy query matched against model id, display name, and aliases; at most 256 characters
    #[param(example = "claude-opus-4")]
    pub q: String,
    /// Restrict suggestions to a specific provider
    #[param(example = "anthropic")]
    pub provider: Option<String>,
    /// Maximum number of suggestions to return (default 5, max 20)
    #[param(example = 5)]
    pub limit: Option<usize>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SuggestResult {
    pub id: String,
    pub provider: String,
    pub score: f64,
    pub matched: String,
    pub match_type: String,
}

#[utoipa::path(
    get,
    path = "/api/v1/suggest",
    tag = "Discovery",
    operation_id = "suggest_models",
    summary = "Suggest models",
    description = "Returns ranked fuzzy suggestions for a query string. There is no offset; meta.total_data counts all matches and limit caps the returned items.",
    params(SuggestQuery),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Ranked suggestions",
            body = ApiResponse<Vec<SuggestResult>>,
            examples(
                ("alias" = (
                    summary = "Alias match",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": [
                            {
                                "id": "claude-opus-4-7",
                                "provider": "anthropic",
                                "score": 1.0,
                                "matched": "claude-opus-4",
                                "match_type": "alias"
                            }
                        ],
                        "meta": { "limit": 5, "offset": 0, "total_data": 1, "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 400, description = "Invalid query parameters", body = ApiResponse<crate::response::EmptyData>),
        (status = 304, description = "This suggestion representation matches the supplied ETag")
    )
)]
pub async fn suggest(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    query: Result<Query<SuggestQuery>, QueryRejection>,
) -> Result<Json<ApiResponse<Vec<SuggestResult>>>, ApiError> {
    let Query(params) = query.map_err(|error| ApiError::BadRequest {
        message: error.body_text(),
    })?;
    if params.q.chars().count() > 256 {
        return Err(ApiError::BadRequest {
            message: "query exceeds 256 characters".to_string(),
        });
    }
    if params
        .provider
        .as_ref()
        .is_some_and(|provider| provider.len() > 256)
    {
        return Err(ApiError::BadRequest {
            message: "provider filter exceeds 256 bytes".to_string(),
        });
    }
    let state = state.state.as_ref();

    let provider = params
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|provider| !provider.is_empty());
    let limit = params.limit.filter(|limit| *limit > 0).unwrap_or(5).min(20);

    // Fetch all candidates first to report total_data, then truncate to limit
    let mut all_candidates = fuzzy::top_suggestions(state, &params.q, provider, usize::MAX, 0.7);
    all_candidates.retain(|candidate| {
        state
            .models_by_provider_id
            .get(&(candidate.provider.clone(), candidate.canonical_id.clone()))
            .and_then(|index| state.models.get(*index))
            .is_some()
    });

    let total = all_candidates.len();
    let results: Vec<SuggestResult> = all_candidates
        .into_iter()
        .take(limit)
        .map(|candidate| SuggestResult {
            id: candidate.canonical_id,
            provider: candidate.provider,
            score: (candidate.score * 1000.0).round() / 1000.0,
            matched: candidate.matched,
            match_type: match_type_name(candidate.match_type).to_string(),
        })
        .collect();

    Ok(Json(ApiResponse::paginated_with_context(
        results, limit, 0, total, &context,
    )))
}

fn match_type_name(match_type: fuzzy::MatchType) -> &'static str {
    match match_type {
        fuzzy::MatchType::Id => "id",
        fuzzy::MatchType::Alias => "alias",
        fuzzy::MatchType::DisplayName => "display_name",
    }
}

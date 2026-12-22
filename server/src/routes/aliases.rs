use crate::{
    error::ApiError,
    request::RequestContext,
    response::ApiResponse,
    state::{AppState, CatalogSnapshot},
};
use axum::{
    Extension,
    extract::{Path, Query, rejection::QueryRejection},
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 200;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct AliasFilter {
    /// Page size; default 100, values above 200 are capped, zero uses the default
    #[param(example = 100)]
    pub limit: Option<usize>,
    /// Number of results to skip for pagination
    #[param(example = 0)]
    pub offset: Option<usize>,
}

#[derive(Clone, Serialize, utoipa::ToSchema)]
pub struct AliasMapping {
    alias: String,
    /// Target as recorded in the catalog, usually an unqualified model id; combine with provider
    canonical_id: String,
    /// Creator of the target model, or null when it cannot be resolved to one model
    provider: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/aliases",
    tag = "Catalog",
    operation_id = "list_aliases",
    summary = "List aliases",
    description = "Paginated list of model alias mappings, sorted by alias, with ETag support.",
    params(AliasFilter),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Alias mappings",
            body = ApiResponse<Vec<AliasMapping>>,
            examples(
                ("aliases" = (
                    summary = "Alias list",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": [
                            {
                                "alias": "claude-opus-4",
                                "canonical_id": "claude-opus-4-7",
                                "provider": "anthropic"
                            }
                        ],
                        "meta": { "limit": 100, "offset": 0, "total_data": 1, "timestamp": "2026-05-04T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 400, description = "Invalid query parameters", body = ApiResponse<crate::response::EmptyData>),
        (status = 304, description = "This alias-list representation matches the supplied ETag")
    )
)]
pub async fn list_aliases(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    query: Result<Query<AliasFilter>, QueryRejection>,
) -> impl IntoResponse {
    let Query(filter) = match query {
        Ok(q) => q,
        Err(error) => {
            return ApiError::BadRequest {
                message: error.body_text(),
            }
            .into_response();
        }
    };
    let state = state.state.as_ref();
    let mut all_aliases = state
        .aliases
        .iter()
        .map(|(alias, canonical_id)| alias_mapping(state, alias, canonical_id))
        .collect::<Vec<_>>();
    all_aliases.sort_by(|left, right| left.alias.cmp(&right.alias));

    let total = all_aliases.len();
    let offset = filter.offset.unwrap_or(0).min(total);
    let limit = filter
        .limit
        .filter(|l| *l > 0)
        .map(|limit| limit.min(MAX_LIMIT))
        .unwrap_or(DEFAULT_LIMIT);
    let data: Vec<AliasMapping> = all_aliases.into_iter().skip(offset).take(limit).collect();

    Json(ApiResponse::paginated_with_context(
        data, limit, offset, total, &context,
    ))
    .into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/aliases/{alias}",
    tag = "Catalog",
    operation_id = "get_alias",
    summary = "Get alias",
    description = "Resolves a single alias to its canonical model id and creator. Percent-encode aliases that contain a slash.",
    params(("alias" = String, Path, description = "Alias string", example = "claude-opus-4")),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Alias mapping",
            body = ApiResponse<AliasMapping>,
            examples(
                ("alias" = (
                    summary = "Alias detail",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "alias": "claude-opus-4",
                            "canonical_id": "claude-opus-4-7",
                            "provider": "anthropic"
                        },
                        "meta": { "timestamp": "2026-05-04T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 304, description = "This alias representation matches the supplied ETag"),
        (
            status = 404,
            description = "Alias not found",
            body = ApiResponse<crate::response::EmptyData>,
            examples(
                ("error" = (
                    summary = "Alias not found",
                    value = json!({
                        "success": false,
                        "message": "alias not found",
                        "data": null,
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": { "code": "ALIAS_NOT_FOUND", "details": { "alias": "unknown-alias" } }
                    })
                ))
            )
        )
    )
)]
pub async fn get_alias(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    Path(alias): Path<String>,
) -> impl IntoResponse {
    let state = state.state.as_ref();
    let Some(canonical_id) = state.aliases.get(&alias) else {
        return ApiError::AliasNotFound { alias }.into_response();
    };

    Json(ApiResponse::ok_with_context(
        alias_mapping(state, &alias, canonical_id),
        &context,
    ))
    .into_response()
}

fn alias_mapping(state: &AppState, alias: &str, canonical_id: &str) -> AliasMapping {
    let model = canonical_id
        .split_once('/')
        .and_then(|(provider, id)| {
            state
                .models_by_provider_id
                .get(&(provider.to_string(), id.to_string()))
        })
        .or_else(|| state.models_by_id.get(canonical_id))
        .and_then(|index| state.models.get(*index));
    let provider = model.map(|model| model.provider.clone());

    AliasMapping {
        alias: alias.to_string(),
        canonical_id: canonical_id.to_string(),
        provider,
    }
}

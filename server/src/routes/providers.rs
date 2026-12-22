use crate::{
    catalog::Provider, error::ApiError, request::RequestContext, response::ApiResponse,
    state::CatalogSnapshot,
};
use axum::{
    Extension,
    extract::{Path, Query, rejection::QueryRejection},
    response::{IntoResponse, Json},
};
use serde::Deserialize;
use std::sync::Arc;

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 100;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct ProviderFilter {
    /// Page size; default 50, values above 100 are capped, zero uses the default
    #[param(example = 50)]
    pub limit: Option<usize>,
    /// Number of results to skip for pagination
    #[param(example = 0)]
    pub offset: Option<usize>,
}

#[utoipa::path(
    get,
    path = "/api/v1/providers",
    tag = "Catalog",
    operation_id = "list_providers",
    summary = "List providers",
    description = "Paginated list of model creators (default page size 50, maximum 100) with ETag support. Follow meta.total_data to read every page.",
    params(ProviderFilter),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Provider list",
            body = ApiResponse<Vec<Provider>>,
            examples(
                ("providers" = (
                    summary = "Provider list",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": [
                            {
                                "id": "openai",
                                "display_name": "OpenAI",
                                "website": "https://openai.com",
                                "api_docs": "https://platform.openai.com/docs"
                            }
                        ],
                        "meta": { "limit": 50, "offset": 0, "total_data": 1, "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 400, description = "Invalid query parameters", body = ApiResponse<crate::response::EmptyData>),
        (status = 304, description = "This provider-list representation matches the supplied ETag")
    )
)]
pub async fn list_providers(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    query: Result<Query<ProviderFilter>, QueryRejection>,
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

    let total = state.providers.len();
    let offset = filter.offset.unwrap_or(0).min(total);
    let limit = filter
        .limit
        .filter(|l| *l > 0)
        .map(|limit| limit.min(MAX_LIMIT))
        .unwrap_or(DEFAULT_LIMIT);
    let data: Vec<Provider> = state
        .providers
        .iter()
        .skip(offset)
        .take(limit)
        .cloned()
        .collect();

    Json(ApiResponse::paginated_with_context(
        data, limit, offset, total, &context,
    ))
    .into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/providers/{id}",
    tag = "Catalog",
    operation_id = "get_provider",
    summary = "Get provider",
    description = "Returns metadata for a single provider.",
    params(("id" = String, Path, description = "Provider id", example = "openai")),
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Provider metadata",
            body = ApiResponse<Provider>,
            examples(
                ("provider" = (
                    summary = "Provider detail",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "id": "openai",
                            "display_name": "OpenAI",
                            "website": "https://openai.com",
                            "api_docs": "https://platform.openai.com/docs"
                        },
                        "meta": { "timestamp": "2026-05-04T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 304, description = "This provider representation matches the supplied ETag"),
        (
            status = 404,
            description = "Provider not found",
            body = ApiResponse<crate::response::EmptyData>,
            examples(
                ("error" = (
                    summary = "Provider not found",
                    value = json!({
                        "success": false,
                        "message": "provider not found",
                        "data": null,
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": { "code": "PROVIDER_NOT_FOUND", "details": { "provider": "unknown-provider" } }
                    })
                ))
            )
        )
    )
)]
pub async fn get_provider(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let state = state.state.as_ref();

    let provider = state.providers.iter().find(|provider| provider.id == id);
    match provider {
        None => ApiError::ProviderNotFound { provider: id }.into_response(),
        Some(provider) => {
            Json(ApiResponse::ok_with_context(provider.clone(), &context)).into_response()
        }
    }
}

use crate::{
    request::RequestContext,
    response::{API_CONTRACT_VERSION, ApiResponse, SERVER_VERSION},
    state::CatalogSnapshot,
};
use axum::Extension;
use axum::response::Json;
use serde::Serialize;
use std::sync::Arc;

#[derive(Serialize, utoipa::ToSchema)]
pub struct HealthData {
    pub status: &'static str,
    pub version: &'static str,
    /// REST contract version for the `/api/v1` surface.
    pub api_version: &'static str,
    pub total_models: usize,
    pub total_providers: usize,
    pub total_aliases: usize,
}

#[utoipa::path(
    get,
    path = "/api/v1/health",
    tag = "Observability",
    operation_id = "health",
    summary = "Server health",
    description = "Returns server status and loaded catalog counts.",
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Server health status",
            body = ApiResponse<HealthData>,
            examples(
                ("ok" = (
                    summary = "Healthy server",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "status": "ok",
                            "version": "0.27.0",
                            "api_version": "v1",
                            "total_models": 120,
                            "total_providers": 12,
                            "total_aliases": 40
                        },
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 304, description = "This health representation matches the supplied ETag")
    )
)]
pub async fn health(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
) -> Json<ApiResponse<HealthData>> {
    let state = state.state.as_ref();
    Json(ApiResponse::ok_with_context(
        HealthData {
            status: "ok",
            version: SERVER_VERSION,
            api_version: API_CONTRACT_VERSION,
            total_models: state.models.len(),
            total_providers: state.providers.len(),
            total_aliases: state.aliases.len(),
        },
        &context,
    ))
}

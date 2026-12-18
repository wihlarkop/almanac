use axum::{http::header, response::IntoResponse};

#[utoipa::path(
    get,
    path = "/metrics",
    tag = "Observability",
    operation_id = "metrics",
    summary = "Prometheus metrics",
    description = "Returns Prometheus text exposition format when the metrics feature is enabled.",
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Prometheus metrics in text exposition format",
            content_type = "text/plain; version=0.0.4; charset=utf-8",
            body = String
        )
    )
)]
pub async fn metrics() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        crate::metrics::render(),
    )
}

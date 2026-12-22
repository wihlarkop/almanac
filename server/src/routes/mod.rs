use crate::{
    error::ApiError,
    request::{
        MAX_REQUEST_BODY_BYTES, attach_request_context, enforce_request_timeout,
        handle_method_not_allowed, inject_cache_headers, reject_oversized_payload,
    },
    state::SharedCatalogState,
};
use axum::{
    Router,
    http::{HeaderName, Method, header},
    middleware,
    response::IntoResponse,
};
use std::sync::Arc;
use tower_http::{
    compression::CompressionLayer,
    cors::{Any, CorsLayer},
    limit::RequestBodyLimitLayer,
};
use utoipa::{
    OpenApi as DeriveOpenApi,
    openapi::{OpenApi, RefOr, header::Header},
};
use utoipa_axum::{router::OpenApiRouter, routes};
use utoipa_scalar::{Scalar, Servable};
use utoipa_swagger_ui::SwaggerUi;

mod aliases;
mod catalog;
mod compare;
mod health;
#[cfg(feature = "metrics")]
mod metrics_route;
mod models;
mod providers;
mod root;
mod search;
mod stats;
mod suggest;
mod validate;

#[derive(DeriveOpenApi)]
#[openapi(
    info(
        title = "Almanac API",
        version = env!("CARGO_PKG_VERSION"),
        description = "Model catalog, validation, suggestions, and provider metadata for LLM developers."
    ),
    tags(
        (name = "Catalog", description = "Models, providers, aliases, and comparisons"),
        (name = "Discovery", description = "Fuzzy search and model suggestions"),
        (name = "Validation", description = "Model and parameter validation"),
        (name = "Observability", description = "Server and catalog health"),
        (name = "Root", description = "API landing")
    )
)]
struct ApiDoc;

pub fn router(state: SharedCatalogState, cache: Arc<crate::cache::Cache>) -> Router {
    let (api_router, openapi) = api_router().split_for_parts();
    let openapi = document_response_headers(openapi);

    #[allow(unused_mut)]
    let mut r = api_router
        .merge(docs_router(openapi))
        .fallback(not_found)
        .with_state(Arc::clone(&state));

    #[cfg(feature = "metrics")]
    {
        r = r.layer(middleware::from_fn(crate::metrics::record_request));
    }

    // Layer order: last .layer() is outermost (runs first on request, last on response).
    // attach_request_context must be outermost so every response gets an x-request-id.
    // cache_request must be first .layer() (innermost) so on the response path it runs
    // before CompressionLayer — storing plain JSON, not gzipped bytes.
    r.layer(middleware::from_fn({
        move |req: axum::extract::Request, next: middleware::Next| {
            let c = Arc::clone(&cache);
            async move { crate::cache::cache_request(c, req, next).await }
        }
    }))
    .layer(middleware::from_fn_with_state(
        Arc::clone(&state),
        inject_cache_headers,
    ))
    .layer(CompressionLayer::new())
    .layer(middleware::from_fn(reject_oversized_payload))
    .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES as usize))
    .layer(middleware::from_fn(enforce_request_timeout))
    .layer(middleware::map_response(handle_method_not_allowed))
    .layer(
        CorsLayer::new()
            .allow_origin(Any)
            .allow_methods([Method::GET, Method::POST])
            .allow_headers([
                header::CONTENT_TYPE,
                header::IF_NONE_MATCH,
                HeaderName::from_static("x-request-id"),
            ])
            .expose_headers([
                header::ETAG,
                HeaderName::from_static("x-request-id"),
                HeaderName::from_static("x-cache"),
                HeaderName::from_static("x-ratelimit-remaining"),
                header::RETRY_AFTER,
                HeaderName::from_static(crate::response::CATALOG_REVISION_HEADER),
            ]),
    )
    .layer(middleware::from_fn(attach_request_context))
}

async fn not_found() -> impl IntoResponse {
    ApiError::NotFound {
        message: "route not found".to_string(),
    }
    .into_response()
}

pub fn api_router() -> OpenApiRouter<SharedCatalogState> {
    let api_router = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(root::root))
        .routes(routes!(health::health))
        .routes(routes!(aliases::list_aliases))
        .routes(routes!(aliases::get_alias))
        .routes(routes!(catalog::health))
        .routes(routes!(catalog::issues))
        .routes(routes!(catalog::version))
        .routes(routes!(compare::compare))
        .routes(routes!(providers::list_providers))
        .routes(routes!(providers::get_provider))
        .routes(routes!(models::list_models))
        .routes(routes!(models::get_model))
        .routes(routes!(validate::validate))
        .routes(routes!(search::search))
        .routes(routes!(stats::catalog_stats))
        .routes(routes!(suggest::suggest));

    #[cfg(feature = "metrics")]
    let api_router = api_router.routes(routes!(metrics_route::metrics));

    api_router
}

fn docs_router(openapi: OpenApi) -> Router<SharedCatalogState> {
    Router::new()
        .merge(SwaggerUi::new("/swagger-ui").url("/openapi.json", openapi.clone()))
        .merge(Scalar::with_url("/scalar", openapi))
}

fn document_response_headers(mut openapi: OpenApi) -> OpenApi {
    for (path, item) in &mut openapi.paths.paths {
        let is_api = path.starts_with("/api/v1/");
        if let Some(operation) = item.get.as_mut() {
            document_operation_headers(operation, is_api, is_api);
        }
        if let Some(operation) = item.post.as_mut() {
            document_operation_headers(operation, false, is_api);
        }
    }
    openapi
}

fn document_operation_headers(
    operation: &mut utoipa::openapi::path::Operation,
    is_api_get: bool,
    is_api: bool,
) {
    for (status, response) in &mut operation.responses.responses {
        let RefOr::T(response) = response else {
            continue;
        };
        insert_response_header(response, "X-Request-Id", "Request correlation identifier");
        // Transport rejections (405, 408, 413, 429) and some 500 responses are produced or rebuilt
        // outside the point where the revision header is set, so it is not promised there.
        if is_api && !matches!(status.as_str(), "405" | "408" | "413" | "429" | "500") {
            insert_response_header(
                response,
                "X-Catalog-Revision",
                "Deterministic catalog content revision (SHA-256 hex over canonical providers, models and aliases) of the snapshot that served this response; equals catalog_revision from /api/v1/catalog/version",
            );
        }
        if status.as_str() != "429" {
            insert_response_header(
                response,
                "X-RateLimit-Remaining",
                "Requests remaining when optional rate limiting is enabled",
            );
        }
        match status.as_str() {
            "405" => {
                insert_response_header(response, "Allow", "HTTP methods supported by this resource")
            }
            "429" => {
                insert_response_header(response, "Retry-After", "Seconds to wait before retrying")
            }
            _ => {}
        }
        if is_api_get && matches!(status.as_str(), "200" | "304") {
            insert_response_header(response, "ETag", "Weak validator for this representation");
            insert_response_header(
                response,
                "Cache-Control",
                "Caching policy for this representation",
            );
            insert_response_header(
                response,
                "Last-Modified",
                "Catalog load time represented by this response",
            );
            insert_response_header(
                response,
                "Vary",
                "Representation dimensions used for caching",
            );
            insert_response_header(
                response,
                "X-Cache",
                "Cache result for cache-eligible endpoints (MISS when caching is disabled or uncached, HIT when served from cache)",
            );
        }
    }
}

fn insert_response_header(
    response: &mut utoipa::openapi::response::Response,
    name: &str,
    description: &str,
) {
    response.headers.entry(name.to_string()).or_insert_with(|| {
        let mut header = Header::default();
        header.description = Some(description.to_string());
        RefOr::T(header)
    });
}

use crate::{
    catalog::Model,
    request::RequestContext,
    response::{API_CONTRACT_VERSION, ApiResponse, SERVER_VERSION, catalog_revision},
    state::CatalogSnapshot,
};
use axum::{
    Extension,
    response::{IntoResponse, Json},
};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};
use time::{Date, Month, OffsetDateTime, format_description::well_known::Rfc3339};

const STALE_AFTER_DAYS: i64 = 90;

#[derive(Serialize, utoipa::ToSchema)]
pub struct CatalogHealth {
    pub total_models: usize,
    pub total_providers: usize,
    pub total_aliases: usize,
    pub status_counts: BTreeMap<String, usize>,
    pub missing_pricing_count: usize,
    pub stale_verification_count: usize,
    pub oldest_last_verified: Option<String>,
    pub newest_last_verified: Option<String>,
    /// Quoted form of `catalog_revision`. This is not the HTTP `ETag` of the response.
    pub etag: String,
    /// Deterministic catalog content revision: SHA-256 hex over the canonical providers, models
    /// and aliases loaded by the server. Restarts and reloads of identical content keep the value.
    #[schema(example = "3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f")]
    pub catalog_revision: String,
}

/// Identity of the catalog snapshot and server that produced a response.
#[derive(Serialize, utoipa::ToSchema)]
pub struct CatalogVersion {
    /// Server build version (`almanac-server` crate version).
    #[schema(example = "0.27.0")]
    pub server_version: &'static str,
    /// REST contract version for the `/api/v1` surface.
    #[schema(example = "v1")]
    pub api_version: &'static str,
    /// Deterministic catalog content revision: SHA-256 hex over the canonical providers, models
    /// and aliases loaded by the server. Restarts and reloads of identical content keep the value.
    /// Matches the `X-Catalog-Revision` response header.
    #[schema(example = "3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f")]
    pub catalog_revision: String,
    /// Opaque, process-local snapshot publication counter as a decimal string. It changes on every
    /// restart and every successful reload, even when catalog content is identical. Compare it
    /// only for equality within one server process; use `catalog_revision` for content identity.
    #[schema(example = "340282366920938463463374607431768211")]
    pub generation: String,
    /// RFC 3339 time at which this server process loaded the snapshot.
    #[schema(example = "2026-05-03T00:00:00Z")]
    pub loaded_at: String,
    pub total_providers: usize,
    pub total_models: usize,
    pub total_aliases: usize,
}

#[utoipa::path(
    get,
    path = "/api/v1/catalog/version",
    tag = "Observability",
    operation_id = "catalog_version",
    summary = "Catalog version",
    description = "Identity of the loaded catalog snapshot: server version, REST contract version, deterministic catalog content revision, process-local generation, load time and counts. The catalog_revision value matches the X-Catalog-Revision response header on /api/v1 responses.",
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Catalog snapshot identity",
            body = ApiResponse<CatalogVersion>,
            examples(
                ("version" = (
                    summary = "Catalog version",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "server_version": "0.27.0",
                            "api_version": "v1",
                            "catalog_revision": "3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f",
                            "generation": "340282366920938463463374607431768211",
                            "loaded_at": "2026-05-03T00:00:00Z",
                            "total_providers": 62,
                            "total_models": 817,
                            "total_aliases": 120
                        },
                        "meta": { "timestamp": "2026-05-03T00:00:01Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 304, description = "This catalog-version representation matches the supplied ETag")
    )
)]
pub async fn version(
    Extension(snapshot): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
) -> impl IntoResponse {
    let state = snapshot.state.as_ref();
    Json(ApiResponse::ok_with_context(
        CatalogVersion {
            server_version: SERVER_VERSION,
            api_version: API_CONTRACT_VERSION,
            catalog_revision: catalog_revision(state).to_string(),
            generation: snapshot.generation.to_string(),
            loaded_at: state.loaded_at.format(&Rfc3339).unwrap_or_default(),
            total_providers: state.providers.len(),
            total_models: state.models.len(),
            total_aliases: state.aliases.len(),
        },
        &context,
    ))
    .into_response()
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CatalogIssues {
    stale_models: Vec<ModelIssue>,
    missing_pricing_models: Vec<ModelIssue>,
    deprecated_models: Vec<ModelIssue>,
    retired_models: Vec<ModelIssue>,
    replacement_gaps: Vec<ModelIssue>,
}

#[derive(Clone, Serialize, utoipa::ToSchema)]
pub struct ModelIssue {
    provider: String,
    id: String,
    display_name: String,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    last_verified: Option<String>,
    replacement: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/catalog/health",
    tag = "Observability",
    operation_id = "catalog_health",
    summary = "Catalog health",
    description = "Summary of catalog quality metrics (stale, missing pricing, etc.).",
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Catalog health summary",
            body = ApiResponse<CatalogHealth>,
            examples(
                ("summary" = (
                    summary = "Catalog health",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "total_models": 42,
                            "total_providers": 5,
                            "total_aliases": 12,
                            "status_counts": { "active": 35, "deprecated": 7 },
                            "missing_pricing_count": 1,
                            "stale_verification_count": 3,
                            "oldest_last_verified": "2026-02-01",
                            "newest_last_verified": "2026-05-02",
                            "etag": "\"3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f\"",
                            "catalog_revision": "3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f"
                        },
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 304, description = "This catalog-health representation matches the supplied ETag")
    )
)]
pub async fn health(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
) -> impl IntoResponse {
    let state = state.state.as_ref();

    let today = OffsetDateTime::now_utc().date();
    let stale_before = today - time::Duration::days(STALE_AFTER_DAYS);
    let mut status_counts = BTreeMap::new();
    let mut missing_pricing_count = 0;
    let mut stale_verification_count = 0;
    let mut oldest_last_verified: Option<Date> = None;
    let mut newest_last_verified: Option<Date> = None;

    for model in &state.models {
        *status_counts
            .entry(model.status.as_str().to_string())
            .or_insert(0) += 1;
        if model.pricing_is_missing() {
            missing_pricing_count += 1;
        }
        if let Some(last_verified) = model.last_verified.as_deref().and_then(parse_catalog_date) {
            if last_verified < stale_before {
                stale_verification_count += 1;
            }
            oldest_last_verified = Some(
                oldest_last_verified
                    .map(|date| date.min(last_verified))
                    .unwrap_or(last_verified),
            );
            newest_last_verified = Some(
                newest_last_verified
                    .map(|date| date.max(last_verified))
                    .unwrap_or(last_verified),
            );
        } else {
            stale_verification_count += 1;
        }
    }

    Json(ApiResponse::ok_with_context(
        CatalogHealth {
            total_models: state.models.len(),
            total_providers: state.providers.len(),
            total_aliases: state.aliases.len(),
            status_counts,
            missing_pricing_count,
            stale_verification_count,
            oldest_last_verified: oldest_last_verified.map(|date| date.to_string()),
            newest_last_verified: newest_last_verified.map(|date| date.to_string()),
            etag: state.etag.clone(),
            catalog_revision: catalog_revision(state).to_string(),
        },
        &context,
    ))
    .into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/catalog/issues",
    tag = "Observability",
    operation_id = "catalog_issues",
    summary = "Catalog issues",
    description = "Detailed lists of stale, deprecated, retired, and gap models.",
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Catalog issue details",
            body = ApiResponse<CatalogIssues>,
            examples(
                ("issues" = (
                    summary = "Catalog issues",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "stale_models": [],
                            "missing_pricing_models": [],
                            "deprecated_models": [],
                            "retired_models": [],
                            "replacement_gaps": []
                        },
                        "meta": { "timestamp": "2026-05-04T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (status = 304, description = "This catalog-issues representation matches the supplied ETag")
    )
)]
pub async fn issues(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
) -> impl IntoResponse {
    let state = state.state.as_ref();

    let today = OffsetDateTime::now_utc().date();
    let stale_before = today - time::Duration::days(STALE_AFTER_DAYS);

    let mut stale_models = Vec::new();
    let mut missing_pricing_models = Vec::new();
    let mut deprecated_models = Vec::new();
    let mut retired_models = Vec::new();
    let mut replacement_gaps = Vec::new();

    for model in &state.models {
        let issue = model_issue(model);

        if model
            .last_verified
            .as_deref()
            .and_then(parse_catalog_date)
            .map(|last_verified| last_verified < stale_before)
            .unwrap_or(true)
        {
            stale_models.push(issue.clone());
        }
        if model.pricing_is_missing() {
            missing_pricing_models.push(issue.clone());
        }
        if model.status.as_str() == "deprecated" {
            deprecated_models.push(issue.clone());
        }
        if model.status.as_str() == "retired" {
            retired_models.push(issue.clone());
        }
        if matches!(model.status.as_str(), "deprecated" | "retired") && model.replacement.is_none()
        {
            replacement_gaps.push(issue);
        }
    }

    let data = CatalogIssues {
        stale_models,
        missing_pricing_models,
        deprecated_models,
        retired_models,
        replacement_gaps,
    };

    Json(ApiResponse::ok_with_context(data, &context)).into_response()
}

fn model_issue(model: &Model) -> ModelIssue {
    ModelIssue {
        provider: model.provider.clone(),
        id: model.id.clone(),
        display_name: model.display_name.clone(),
        status: model.status.as_str().to_string(),
        last_verified: model.last_verified.clone(),
        replacement: model.replacement.clone(),
    }
}

fn parse_catalog_date(value: &str) -> Option<Date> {
    let mut parts = value.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }

    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

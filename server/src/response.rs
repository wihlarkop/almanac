use crate::{request::RequestContext, state::AppState};
use serde::Serialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Server build version (the `almanac-server` crate version).
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// REST contract version served under `/api/v1`. Changes here are additive only; a breaking
/// contract change would ship under a new path prefix and a new value.
pub const API_CONTRACT_VERSION: &str = "v1";

/// Response header carrying the catalog content revision of the snapshot that served a response.
pub const CATALOG_REVISION_HEADER: &str = "x-catalog-revision";

/// Deterministic catalog content revision: the canonical SHA-256 snapshot hash held in
/// `AppState.etag`, without its surrounding quotes (64 lowercase hex characters). It is stable
/// across restarts for identical providers, models and aliases.
pub fn catalog_revision(state: &AppState) -> &str {
    state.etag.trim_matches('"')
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct EmptyData {}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ApiResponse<T> {
    pub success: bool,
    pub message: String,
    pub data: Option<T>,
    pub meta: Meta,
    pub error: Option<ApiErrorBody>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct Meta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_data: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_time_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub timestamp: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ApiErrorBody {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Object)]
    pub details: Option<serde_json::Value>,
}

#[derive(utoipa::IntoResponses)]
pub enum SharedTransportErrorResponses {
    #[response(
        status = 405,
        description = "Method not allowed; the Allow header lists supported methods"
    )]
    MethodNotAllowed(ApiResponse<EmptyData>),
    #[response(status = 408, description = "Request exceeded the server-side timeout")]
    RequestTimeout(ApiResponse<EmptyData>),
    #[response(
        status = 413,
        description = "Request body exceeds the configured size limit"
    )]
    PayloadTooLarge(ApiResponse<EmptyData>),
    #[response(status = 429, description = "Optional per-IP rate limit exceeded")]
    RateLimited(ApiResponse<EmptyData>),
    #[response(status = 500, description = "Unexpected server error")]
    InternalError(ApiResponse<EmptyData>),
}

impl<T> ApiResponse<T> {
    pub fn ok(data: T) -> Self {
        Self {
            success: true,
            message: "OK".to_string(),
            data: Some(data),
            meta: Meta::new(),
            error: None,
        }
    }

    pub fn ok_with_context(data: T, context: &RequestContext) -> Self {
        Self {
            success: true,
            message: "OK".to_string(),
            data: Some(data),
            meta: Meta::from_context(context),
            error: None,
        }
    }

    pub fn paginated(data: T, limit: usize, offset: usize, total_data: usize) -> Self {
        Self {
            success: true,
            message: "OK".to_string(),
            data: Some(data),
            meta: Meta::paginated(limit, offset, total_data),
            error: None,
        }
    }

    pub fn paginated_with_context(
        data: T,
        limit: usize,
        offset: usize,
        total_data: usize,
        context: &RequestContext,
    ) -> Self {
        Self {
            success: true,
            message: "OK".to_string(),
            data: Some(data),
            meta: Meta::paginated_from_context(limit, offset, total_data, context),
            error: None,
        }
    }
}

impl ApiResponse<()> {
    pub fn error(message: impl Into<String>, code: impl Into<String>) -> Self {
        Self::error_with_details(message, code, None)
    }

    pub fn error_with_details(
        message: impl Into<String>,
        code: impl Into<String>,
        details: Option<serde_json::Value>,
    ) -> Self {
        Self {
            success: false,
            message: message.into(),
            data: None,
            meta: Meta::new(),
            error: Some(ApiErrorBody {
                code: code.into(),
                details,
            }),
        }
    }
}

impl Meta {
    pub fn new() -> Self {
        Self {
            limit: None,
            offset: None,
            total_data: None,
            execution_time_seconds: None,
            request_id: None,
            timestamp: timestamp(),
        }
    }

    pub fn from_context(context: &RequestContext) -> Self {
        Self {
            limit: None,
            offset: None,
            total_data: None,
            execution_time_seconds: Some(context.started_at.elapsed().as_secs_f64()),
            request_id: Some(context.request_id.clone()),
            timestamp: timestamp(),
        }
    }

    pub fn paginated(limit: usize, offset: usize, total_data: usize) -> Self {
        Self {
            limit: Some(limit),
            offset: Some(offset),
            total_data: Some(total_data),
            execution_time_seconds: None,
            request_id: None,
            timestamp: timestamp(),
        }
    }

    pub fn paginated_from_context(
        limit: usize,
        offset: usize,
        total_data: usize,
        context: &RequestContext,
    ) -> Self {
        Self {
            limit: Some(limit),
            offset: Some(offset),
            total_data: Some(total_data),
            execution_time_seconds: Some(context.started_at.elapsed().as_secs_f64()),
            request_id: Some(context.request_id.clone()),
            timestamp: timestamp(),
        }
    }
}

impl Default for Meta {
    fn default() -> Self {
        Self::new()
    }
}

fn timestamp() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

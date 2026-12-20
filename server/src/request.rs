use crate::{error::ApiError, response::ApiResponse, state::AppState};
use axum::{
    body::{Body, HttpBody, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Json, Response},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::RwLock;

pub const MAX_REQUEST_BODY_BYTES: u64 = 64 * 1024;
const MAX_VALIDATOR_BODY_BYTES: usize = 10 * 1024 * 1024;

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct RequestContext {
    pub request_id: String,
    pub started_at: Instant,
}

pub async fn attach_request_context(mut request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let query = request
        .uri()
        .query()
        .filter(|q| !q.is_empty())
        .map(ToOwned::to_owned);
    let ip = extract_client_ip(&request);
    let user_agent = request
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let request_id = request_id_from_headers(request.headers());

    let started_at = Instant::now();
    request.extensions_mut().insert(RequestContext {
        request_id: request_id.clone(),
        started_at,
    });

    let mut response = next.run(request).await;
    normalize_non_json_error(&mut response);
    let status = response.status().as_u16();
    let latency_ms = started_at.elapsed().as_secs_f64() * 1000.0;
    match status {
        500..=599 => tracing::error!(
            request_id = %request_id,
            method = %method,
            path = %path,
            query = query.as_deref().unwrap_or(""),
            ip = %ip,
            user_agent = user_agent.as_deref().unwrap_or(""),
            status,
            latency_ms,
            "request completed"
        ),
        400..=499 => tracing::warn!(
            request_id = %request_id,
            method = %method,
            path = %path,
            query = query.as_deref().unwrap_or(""),
            ip = %ip,
            user_agent = user_agent.as_deref().unwrap_or(""),
            status,
            latency_ms,
            "request completed"
        ),
        _ => tracing::info!(
            request_id = %request_id,
            method = %method,
            path = %path,
            query = query.as_deref().unwrap_or(""),
            ip = %ip,
            user_agent = user_agent.as_deref().unwrap_or(""),
            status,
            latency_ms,
            "request completed"
        ),
    }

    if let Ok(value) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    set_security_headers(response.headers_mut());
    response
}

pub async fn enforce_request_timeout(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    match tokio::time::timeout(Duration::from_secs(10), next.run(request)).await {
        Ok(response) => response,
        Err(_) => {
            tracing::warn!(path = %path, timeout_secs = 10, "request timed out");
            (
                StatusCode::REQUEST_TIMEOUT,
                Json(ApiResponse::error("request timed out", "REQUEST_TIMEOUT")),
            )
                .into_response()
        }
    }
}

pub async fn reject_oversized_payload(request: Request, next: Next) -> Response {
    let content_length = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());

    if content_length.is_some_and(|length| length > MAX_REQUEST_BODY_BYTES) {
        let ip = extract_client_ip(&request);
        let path = request.uri().path().to_string();
        tracing::warn!(
            ip = %ip,
            path = %path,
            content_length = content_length.unwrap_or(0),
            limit = MAX_REQUEST_BODY_BYTES,
            "request body too large"
        );
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(ApiResponse::error(
                "request body too large",
                "PAYLOAD_TOO_LARGE",
            )),
        )
            .into_response();
    }

    next.run(request).await
}

fn new_request_id() -> String {
    let count = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("req-{nanos:x}-{count:x}")
}

// --- Rate limiting ---

const CLEANUP_THRESHOLD: usize = 50_000;

struct Window {
    count: u32,
    started_at: Instant,
}

pub struct MemoryRateLimiter {
    map: Arc<Mutex<HashMap<IpAddr, Window>>>,
    limit: u32,
    window: Duration,
}

impl MemoryRateLimiter {
    pub fn new(requests_per_second: u32) -> Self {
        Self {
            map: Arc::new(Mutex::new(HashMap::new())),
            limit: requests_per_second,
            window: Duration::from_secs(1),
        }
    }

    pub fn check(&self, ip: IpAddr) -> RateLimitResult {
        let now = Instant::now();
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());

        if map.len() >= CLEANUP_THRESHOLD {
            let window = self.window;
            map.retain(|_, w| now.duration_since(w.started_at) < window);
        }

        let window = map.entry(ip).or_insert(Window {
            count: 0,
            started_at: now,
        });

        if now.duration_since(window.started_at) >= self.window {
            window.count = 1;
            window.started_at = now;
            RateLimitResult::Allowed {
                remaining: self.limit - 1,
            }
        } else if window.count < self.limit {
            window.count += 1;
            RateLimitResult::Allowed {
                remaining: self.limit - window.count,
            }
        } else {
            let retry_after = self
                .window
                .saturating_sub(now.duration_since(window.started_at));
            RateLimitResult::Limited {
                retry_after_secs: retry_after.as_secs().max(1),
            }
        }
    }
}

pub struct RedisRateLimiter {
    conn: redis::aio::ConnectionManager,
    limit: u32,
    window_secs: u64,
}

impl RedisRateLimiter {
    pub async fn new(client: &redis::Client, limit: u32, window_secs: u64) -> anyhow::Result<Self> {
        let conn = client.get_connection_manager().await?;
        Ok(Self {
            conn,
            limit,
            window_secs,
        })
    }

    pub async fn check(&self, ip: IpAddr) -> RateLimitResult {
        // Atomic fixed-window counter: INCR sets TTL only on first call in window.
        let script = redis::Script::new(
            r#"
            local current = redis.call('INCR', KEYS[1])
            if current == 1 then
                redis.call('EXPIRE', KEYS[1], ARGV[1])
            end
            local ttl = redis.call('TTL', KEYS[1])
            return {current, ttl}
            "#,
        );
        let key = format!("almanac:rl:{ip}");
        let mut conn = self.conn.clone();
        match script
            .key(&key)
            .arg(self.window_secs)
            .invoke_async::<(i64, i64)>(&mut conn)
            .await
        {
            Ok((count, ttl)) => {
                let count = count as u32;
                if count <= self.limit {
                    RateLimitResult::Allowed {
                        remaining: self.limit.saturating_sub(count),
                    }
                } else {
                    RateLimitResult::Limited {
                        retry_after_secs: ttl.max(1) as u64,
                    }
                }
            }
            // Fail open: if Redis is unavailable, allow the request.
            Err(_) => RateLimitResult::Allowed {
                remaining: self.limit,
            },
        }
    }
}

pub enum RateLimiter {
    Memory(MemoryRateLimiter),
    Redis(RedisRateLimiter),
}

impl RateLimiter {
    pub async fn check(&self, ip: IpAddr) -> RateLimitResult {
        match self {
            Self::Memory(m) => m.check(ip),
            Self::Redis(r) => r.check(ip).await,
        }
    }
}

pub enum RateLimitResult {
    Allowed { remaining: u32 },
    Limited { retry_after_secs: u64 },
}

pub async fn enforce_rate_limit(
    limiter: Arc<RateLimiter>,
    request: Request,
    next: Next,
) -> Response {
    if request.method() == axum::http::Method::OPTIONS {
        return next.run(request).await;
    }
    let ip = extract_client_ip(&request);
    match limiter.check(ip).await {
        RateLimitResult::Allowed { remaining } => {
            let mut response = next.run(request).await;
            if let Ok(value) = HeaderValue::from_str(&remaining.to_string()) {
                response
                    .headers_mut()
                    .insert("x-ratelimit-remaining", value);
            }
            response
        }
        RateLimitResult::Limited { retry_after_secs } => {
            let path = request.uri().path().to_string();
            let request_id = request_id_from_headers(request.headers());
            tracing::warn!(
                request_id = %request_id,
                ip = %ip,
                path = %path,
                retry_after_secs,
                "rate limit exceeded"
            );
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                Json(ApiResponse::error(
                    "rate limit exceeded",
                    "RATE_LIMIT_EXCEEDED",
                )),
            )
                .into_response();
            if let Ok(value) = HeaderValue::from_str(&retry_after_secs.to_string()) {
                response.headers_mut().insert("retry-after", value);
            }
            if let Ok(value) = HeaderValue::from_str(&request_id) {
                response.headers_mut().insert("x-request-id", value);
            }
            if request.headers().contains_key(header::ORIGIN) {
                response.headers_mut().insert(
                    HeaderName::from_static("access-control-allow-origin"),
                    HeaderValue::from_static("*"),
                );
                response.headers_mut().insert(
                    HeaderName::from_static("access-control-expose-headers"),
                    HeaderValue::from_static(
                        "etag, x-request-id, x-cache, x-ratelimit-remaining, retry-after",
                    ),
                );
            }
            set_security_headers(response.headers_mut());
            response
        }
    }
}

fn extract_client_ip(request: &Request) -> IpAddr {
    if trust_proxy_headers()
        && let Some(ip) = request
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
            .or_else(|| {
                request
                    .headers()
                    .get("x-real-ip")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<IpAddr>().ok())
            })
    {
        return ip;
    }

    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

fn trust_proxy_headers() -> bool {
    std::env::var("TRUST_PROXY_HEADERS").is_ok_and(|value| value.eq_ignore_ascii_case("true"))
}

pub async fn handle_method_not_allowed(response: Response) -> Response {
    if response.status() == StatusCode::METHOD_NOT_ALLOWED {
        let allow = response.headers().get(header::ALLOW).cloned();
        let mut normalized = (
            StatusCode::METHOD_NOT_ALLOWED,
            Json(ApiResponse::error(
                "method not allowed",
                "METHOD_NOT_ALLOWED",
            )),
        )
            .into_response();
        if let Some(allow) = allow {
            normalized.headers_mut().insert(header::ALLOW, allow);
        }
        return normalized;
    }
    response
}

// --- Cache headers middleware ---

pub async fn inject_cache_headers(
    State(state): State<Arc<RwLock<AppState>>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    let is_api_get = request.method() == axum::http::Method::GET && path.starts_with("/api/v1/");
    let query = request.uri().query().unwrap_or_default().to_string();
    let validators: Vec<String> = request
        .headers()
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok().map(ToOwned::to_owned))
        .collect();
    let context = request.extensions().get::<RequestContext>().cloned();
    let response = next.run(request).await;

    if !is_api_get || response.status() != StatusCode::OK {
        return response;
    }

    let cache_hit = response
        .headers()
        .get("x-cache")
        .and_then(|value| value.to_str().ok())
        == Some("HIT");
    let (mut parts, body) = response.into_parts();
    let loaded_at = state.read().await.loaded_at;
    if let Ok(value) = HeaderValue::from_str(&format_http_date(loaded_at)) {
        parts.headers.insert(header::LAST_MODIFIED, value);
    }
    if body
        .size_hint()
        .upper()
        .is_none_or(|size| size > MAX_VALIDATOR_BODY_BYTES as u64)
    {
        return Response::from_parts(parts, body);
    }
    let bytes = match to_bytes(body, MAX_VALIDATOR_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::error!(%error, path = %path, "unable to read response for validator");
            return ApiError::Internal(anyhow::anyhow!("response validator generation failed"))
                .into_response();
        }
    };
    let bytes = if cache_hit {
        refresh_cached_metadata(&bytes, context.as_ref()).unwrap_or_else(|| bytes.clone())
    } else {
        bytes
    };
    let etag = representation_etag(&path, &query, &bytes);

    let cache_control = if !path.starts_with("/api/v1/")
        || path == "/api/v1/health"
        || path == "/api/v1/catalog/health"
    {
        "no-store"
    } else {
        "public, max-age=300, stale-while-revalidate=60"
    };
    parts.headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    parts.headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("generated ETag is valid"),
    );
    parts
        .headers
        .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    if cache_hit {
        parts.headers.remove(header::CONTENT_LENGTH);
    }

    if validators
        .iter()
        .any(|header| if_none_match_matches(header, &etag))
    {
        let mut not_modified = Response::from_parts(parts, Body::empty());
        *not_modified.status_mut() = StatusCode::NOT_MODIFIED;
        not_modified.headers_mut().remove(header::CONTENT_LENGTH);
        not_modified.headers_mut().remove(header::CONTENT_TYPE);
        return not_modified;
    }

    Response::from_parts(parts, Body::from(bytes))
}

fn format_http_date(dt: OffsetDateTime) -> String {
    let weekday = match dt.weekday() {
        time::Weekday::Monday => "Mon",
        time::Weekday::Tuesday => "Tue",
        time::Weekday::Wednesday => "Wed",
        time::Weekday::Thursday => "Thu",
        time::Weekday::Friday => "Fri",
        time::Weekday::Saturday => "Sat",
        time::Weekday::Sunday => "Sun",
    };
    let month = match dt.month() {
        time::Month::January => "Jan",
        time::Month::February => "Feb",
        time::Month::March => "Mar",
        time::Month::April => "Apr",
        time::Month::May => "May",
        time::Month::June => "Jun",
        time::Month::July => "Jul",
        time::Month::August => "Aug",
        time::Month::September => "Sep",
        time::Month::October => "Oct",
        time::Month::November => "Nov",
        time::Month::December => "Dec",
    };
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        weekday,
        dt.day(),
        month,
        dt.year(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    )
}

fn request_id_from_headers(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
        })
        .map(ToOwned::to_owned)
        .unwrap_or_else(new_request_id)
}

fn representation_etag(path: &str, query: &str, body: &[u8]) -> String {
    let normalized_body = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|mut value| {
            let meta = value.get_mut("meta")?.as_object_mut()?;
            meta.remove("request_id");
            meta.remove("timestamp");
            meta.remove("execution_time_seconds");
            serde_json::to_vec(&value).ok()
        })
        .unwrap_or_else(|| body.to_vec());
    let mut hasher = Sha256::new();
    for part in [
        path.as_bytes(),
        query.as_bytes(),
        normalized_body.as_slice(),
    ] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    format!("W/\"{}\"", hex::encode(hasher.finalize()))
}

fn if_none_match_matches(value: &str, current: &str) -> bool {
    let current = current.strip_prefix("W/").unwrap_or(current);
    let mut quoted = false;
    let mut start = 0;
    for (index, byte) in value.bytes().enumerate() {
        if byte == b'"' {
            quoted = !quoted;
        } else if byte == b',' && !quoted {
            if matches_etag_token(&value[start..index], current) {
                return true;
            }
            start = index + 1;
        }
    }
    matches_etag_token(&value[start..], current)
}

fn matches_etag_token(token: &str, current: &str) -> bool {
    let token = token.trim();
    if token == "*" {
        return true;
    }
    token.strip_prefix("W/").unwrap_or(token) == current
}

fn refresh_cached_metadata(
    body: &[u8],
    context: Option<&RequestContext>,
) -> Option<axum::body::Bytes> {
    let context = context?;
    let mut value = serde_json::from_slice::<serde_json::Value>(body).ok()?;
    let meta = value.get_mut("meta")?.as_object_mut()?;
    meta.insert(
        "request_id".to_string(),
        serde_json::Value::String(context.request_id.clone()),
    );
    meta.insert(
        "timestamp".to_string(),
        serde_json::Value::String(
            OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string()),
        ),
    );
    meta.insert(
        "execution_time_seconds".to_string(),
        serde_json::json!(context.started_at.elapsed().as_secs_f64()),
    );
    serde_json::to_vec(&value).ok().map(Into::into)
}

fn normalize_non_json_error(response: &mut Response) {
    if !response.status().is_client_error() && !response.status().is_server_error() {
        return;
    }
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    if is_json {
        return;
    }
    let status = response.status();
    let (message, code) = match status {
        StatusCode::BAD_REQUEST => ("invalid request", "BAD_REQUEST"),
        StatusCode::NOT_FOUND => ("resource not found", "NOT_FOUND"),
        StatusCode::METHOD_NOT_ALLOWED => ("method not allowed", "METHOD_NOT_ALLOWED"),
        StatusCode::PAYLOAD_TOO_LARGE => ("request body too large", "PAYLOAD_TOO_LARGE"),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ("unsupported media type", "UNSUPPORTED_MEDIA_TYPE"),
        StatusCode::UNPROCESSABLE_ENTITY => {
            ("request could not be processed", "UNPROCESSABLE_ENTITY")
        }
        StatusCode::REQUEST_TIMEOUT => ("request timed out", "REQUEST_TIMEOUT"),
        StatusCode::TOO_MANY_REQUESTS => ("rate limit exceeded", "RATE_LIMIT_EXCEEDED"),
        StatusCode::GATEWAY_TIMEOUT => ("gateway timeout", "GATEWAY_TIMEOUT"),
        _ if status.is_server_error() => ("internal server error", "INTERNAL_SERVER_ERROR"),
        _ => ("request failed", "HTTP_ERROR"),
    };
    let error = Json(ApiResponse::error(message, code)).into_response();
    let (_, error_body) = error.into_parts();
    *response.body_mut() = error_body;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response.headers_mut().remove(header::CONTENT_LENGTH);
    response.headers_mut().remove(header::CONTENT_ENCODING);
}

// --- Security headers ---

fn set_security_headers(headers: &mut axum::http::HeaderMap) {
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
}

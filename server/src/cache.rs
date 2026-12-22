use crate::state::CatalogSnapshot;
use axum::{
    body::{Body, HttpBody},
    extract::Request,
    http::{HeaderName, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use hex;
use redis::aio::ConnectionManager;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    str::FromStr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Default maximum number of entries retained in the in-memory cache.
pub const DEFAULT_MAX_MEMORY_ENTRIES: usize = 512;
/// Default maximum approximate total bytes retained in the in-memory cache.
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
/// Default maximum size (in bytes) of a single cached response entry.
pub const DEFAULT_MAX_ENTRY_BYTES: usize = 10 * 1024 * 1024;
/// Default timeout applied to individual Redis GET/SET operations.
pub const DEFAULT_REDIS_TIMEOUT: Duration = Duration::from_millis(500);

/// A cached HTTP response: headers and serialized JSON body.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct CachedEntry {
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl CachedEntry {
    fn approx_size(&self) -> usize {
        self.headers
            .iter()
            .fold(self.body.len(), |acc, (name, value)| {
                acc.saturating_add(name.len()).saturating_add(value.len())
            })
    }

    fn is_valid_schema(&self, max_entry_bytes: usize) -> bool {
        self.approx_size() <= max_entry_bytes
            && self.headers.iter().all(|(name, _)| !name.is_empty())
    }
}

// --- Memory backend ---

struct MemoryCacheEntry {
    entry: CachedEntry,
    expires_at: Instant,
    size_bytes: usize,
    last_accessed: u64,
}

struct MemoryCacheState {
    map: HashMap<String, MemoryCacheEntry>,
    order: VecDeque<(String, u64)>,
    total_bytes: usize,
    seq: u64,
}

struct MemoryCache {
    state: Mutex<MemoryCacheState>,
    max_entries: usize,
    max_total_bytes: usize,
    max_entry_bytes: usize,
}

impl MemoryCache {
    fn new() -> Self {
        Self::with_limits(
            DEFAULT_MAX_MEMORY_ENTRIES,
            DEFAULT_MAX_MEMORY_BYTES,
            DEFAULT_MAX_ENTRY_BYTES,
        )
    }

    fn with_limits(max_entries: usize, max_total_bytes: usize, max_entry_bytes: usize) -> Self {
        Self {
            state: Mutex::new(MemoryCacheState {
                map: HashMap::new(),
                order: VecDeque::new(),
                total_bytes: 0,
                seq: 0,
            }),
            max_entries,
            max_total_bytes,
            max_entry_bytes,
        }
    }

    fn stats(&self) -> (usize, usize) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (state.map.len(), state.total_bytes)
    }

    fn get(&self, key: &str) -> Option<CachedEntry> {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let is_live = state.map.get(key).is_some_and(|item| item.expires_at > now);

        if !is_live {
            if let Some(removed) = state.map.remove(key) {
                state.total_bytes = state.total_bytes.saturating_sub(removed.size_bytes);
            }
            return None;
        }

        state.seq = state.seq.wrapping_add(1);
        let seq = state.seq;
        let item = state.map.get_mut(key)?;
        item.last_accessed = seq;
        let cloned = item.entry.clone();
        state.order.push_back((key.to_string(), seq));

        if state.order.len() > state.map.len().saturating_mul(4).max(64) {
            let MemoryCacheState { map, order, .. } = &mut *state;
            order.retain(|(k, s)| map.get(k).is_some_and(|item| item.last_accessed == *s));
        }

        Some(cloned)
    }

    fn set(&self, key: &str, entry: &CachedEntry, ttl: Duration) {
        let entry_bytes = entry.approx_size().saturating_add(key.len());
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());

        if ttl.is_zero()
            || self.max_entries == 0
            || entry_bytes > self.max_entry_bytes
            || entry_bytes > self.max_total_bytes
        {
            if let Some(removed) = state.map.remove(key) {
                state.total_bytes = state.total_bytes.saturating_sub(removed.size_bytes);
            }
            return;
        }

        let now = Instant::now();
        let mut expired_bytes = 0usize;
        state.map.retain(|_, item| {
            if item.expires_at > now {
                true
            } else {
                expired_bytes = expired_bytes.saturating_add(item.size_bytes);
                false
            }
        });
        state.total_bytes = state.total_bytes.saturating_sub(expired_bytes);

        if let Some(removed) = state.map.remove(key) {
            state.total_bytes = state.total_bytes.saturating_sub(removed.size_bytes);
        }

        while state.map.len() >= self.max_entries
            || state.total_bytes.saturating_add(entry_bytes) > self.max_total_bytes
        {
            let Some((candidate_key, candidate_seq)) = state.order.pop_front() else {
                break;
            };
            if state
                .map
                .get(&candidate_key)
                .is_some_and(|item| item.last_accessed == candidate_seq)
                && let Some(evicted) = state.map.remove(&candidate_key)
            {
                state.total_bytes = state.total_bytes.saturating_sub(evicted.size_bytes);
            }
        }

        state.seq = state.seq.wrapping_add(1);
        let seq = state.seq;
        state.map.insert(
            key.to_string(),
            MemoryCacheEntry {
                entry: entry.clone(),
                expires_at: now + ttl,
                size_bytes: entry_bytes,
                last_accessed: seq,
            },
        );
        state.total_bytes = state.total_bytes.saturating_add(entry_bytes);
        state.order.push_back((key.to_string(), seq));
        if state.order.len() > state.map.len().saturating_mul(4).max(64) {
            let MemoryCacheState { map, order, .. } = &mut *state;
            order.retain(|(k, s)| map.get(k).is_some_and(|item| item.last_accessed == *s));
        }
    }
}

// --- Redis backend ---

struct RedisCache {
    conn: ConnectionManager,
    timeout: Duration,
    max_entry_bytes: usize,
}

impl RedisCache {
    fn new(conn: ConnectionManager) -> Self {
        Self::with_limits(conn, DEFAULT_REDIS_TIMEOUT, DEFAULT_MAX_ENTRY_BYTES)
    }

    fn with_limits(conn: ConnectionManager, timeout: Duration, max_entry_bytes: usize) -> Self {
        Self {
            conn,
            timeout,
            max_entry_bytes,
        }
    }

    async fn get(&self, key: &str) -> Option<CachedEntry> {
        let mut conn = self.conn.clone();
        let result = tokio::time::timeout(
            self.timeout,
            redis::cmd("GET")
                .arg(key)
                .query_async::<Option<String>>(&mut conn),
        )
        .await;

        let raw = match result {
            Ok(Ok(value)) => value?,
            Ok(Err(error)) => {
                #[cfg(feature = "metrics")]
                crate::metrics::record_cache_request("error");
                tracing::warn!(%error, key = %key, "redis cache GET failed");
                return None;
            }
            Err(_) => {
                #[cfg(feature = "metrics")]
                crate::metrics::record_cache_request("error");
                tracing::warn!(key = %key, timeout_ms = self.timeout.as_millis(), "redis cache GET timed out");
                return None;
            }
        };

        if raw.len() > self.max_entry_bytes {
            tracing::warn!(
                key = %key,
                bytes = raw.len(),
                max_bytes = self.max_entry_bytes,
                "redis cache entry exceeded max size on read"
            );
            return None;
        }

        let entry: CachedEntry = match serde_json::from_str(&raw) {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::warn!(%error, key = %key, "redis cache entry had invalid format");
                return None;
            }
        };

        if !entry.is_valid_schema(self.max_entry_bytes) {
            tracing::warn!(key = %key, "redis cache entry failed schema validation");
            return None;
        }

        Some(entry)
    }

    async fn set(&self, key: &str, entry: &CachedEntry, ttl: Duration) {
        if ttl.is_zero() || !entry.is_valid_schema(self.max_entry_bytes) {
            return;
        }
        let Ok(serialized) = serde_json::to_string(entry) else {
            return;
        };
        if serialized.len() > self.max_entry_bytes {
            tracing::warn!(
                key = %key,
                bytes = serialized.len(),
                max_bytes = self.max_entry_bytes,
                "redis cache entry exceeded max size on write"
            );
            return;
        }
        let secs = ttl.as_secs().max(1);
        let mut conn = self.conn.clone();
        match tokio::time::timeout(
            self.timeout,
            redis::cmd("SET")
                .arg(key)
                .arg(serialized)
                .arg("EX")
                .arg(secs)
                .query_async::<()>(&mut conn),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                #[cfg(feature = "metrics")]
                crate::metrics::record_cache_request("error");
                tracing::warn!(%error, key = %key, "redis cache SET failed");
            }
            Err(_) => {
                #[cfg(feature = "metrics")]
                crate::metrics::record_cache_request("error");
                tracing::warn!(key = %key, timeout_ms = self.timeout.as_millis(), "redis cache SET timed out");
            }
        }
    }
}

// --- Public enum ---

enum CacheInner {
    Noop,
    Memory(MemoryCache),
    Redis(RedisCache),
}

pub struct Cache {
    inner: CacheInner,
    ttl: Duration,
}

impl Cache {
    pub fn noop() -> Self {
        Self {
            inner: CacheInner::Noop,
            ttl: Duration::ZERO,
        }
    }

    pub fn memory(ttl: Duration) -> Self {
        Self {
            inner: CacheInner::Memory(MemoryCache::new()),
            ttl,
        }
    }

    pub fn memory_with_limits(
        ttl: Duration,
        max_entries: usize,
        max_total_bytes: usize,
        max_entry_bytes: usize,
    ) -> Self {
        Self {
            inner: CacheInner::Memory(MemoryCache::with_limits(
                max_entries,
                max_total_bytes,
                max_entry_bytes,
            )),
            ttl,
        }
    }

    pub fn redis(conn: ConnectionManager, ttl: Duration) -> Self {
        Self {
            inner: CacheInner::Redis(RedisCache::new(conn)),
            ttl,
        }
    }

    pub fn redis_with_limits(
        conn: ConnectionManager,
        ttl: Duration,
        timeout: Duration,
        max_entry_bytes: usize,
    ) -> Self {
        Self {
            inner: CacheInner::Redis(RedisCache::with_limits(conn, timeout, max_entry_bytes)),
            ttl,
        }
    }

    pub fn memory_stats(&self) -> Option<(usize, usize)> {
        match &self.inner {
            CacheInner::Memory(c) => Some(c.stats()),
            CacheInner::Noop | CacheInner::Redis(_) => None,
        }
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    pub async fn get(&self, key: &str) -> Option<CachedEntry> {
        match &self.inner {
            CacheInner::Noop => None,
            CacheInner::Memory(c) => c.get(key),
            CacheInner::Redis(c) => c.get(key).await,
        }
    }

    pub async fn set(&self, key: &str, entry: &CachedEntry, ttl: Duration) {
        match &self.inner {
            CacheInner::Noop => {}
            CacheInner::Memory(c) => c.set(key, entry, ttl),
            CacheInner::Redis(c) => c.set(key, entry, ttl).await,
        }
    }
}

// --- Cache key ---

/// Builds a deterministic cache key. Distinct query keys are sorted; repeated-key order is kept
/// because some query decoders assign meaning to repeated values. The catalog revision scopes the
/// entry to the exact loaded snapshot.
pub fn build_cache_key(generation: u128, etag: &str, path: &str, query: &str) -> String {
    let mut pairs: Vec<&str> = query.split('&').filter(|s| !s.is_empty()).collect();
    let mut keys = std::collections::HashSet::new();
    let unique_keys = pairs
        .iter()
        .all(|pair| keys.insert(pair.split_once('=').map_or(*pair, |(key, _)| key)));
    let normalized = if unique_keys {
        pairs.sort_unstable();
        pairs.join("&")
    } else {
        query.to_string()
    };

    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    let query_hash = hex::encode(hasher.finalize());

    let etag_clean = etag.trim_matches('"');
    format!("almanac:response-v3:{generation}:{etag_clean}:{path}:{query_hash}")
}

// --- Cache middleware ---

/// Tower middleware: intercepts cacheable GET requests, returns cached responses on HIT,
/// stores new responses on MISS. Non-cacheable requests pass through unchanged.
pub async fn cache_request(cache: Arc<Cache>, request: Request, next: Next) -> Response {
    let Some(snapshot) = request.extensions().get::<Arc<CatalogSnapshot>>().cloned() else {
        tracing::error!("catalog snapshot missing from cache request context");
        return next.run(request).await;
    };
    let is_get = request.method() == Method::GET;
    let path = request.uri().path().to_string();
    // Health and catalog-health include liveness/freshness signals, and catalog-version reports the
    // live snapshot identity. They are served with `no-store` and must not be cached.
    let is_cacheable = is_get
        && path.starts_with("/api/v1/")
        && path != "/api/v1/health"
        && path != "/api/v1/catalog/health"
        && path != "/api/v1/catalog/version";

    if !is_cacheable {
        return next.run(request).await;
    }

    if cache.ttl().is_zero() {
        #[cfg(feature = "metrics")]
        crate::metrics::record_cache_request("miss");
        let mut response = next.run(request).await;
        if response.status() == StatusCode::OK {
            response.headers_mut().insert(
                HeaderName::from_static("x-cache"),
                HeaderValue::from_static("MISS"),
            );
        }
        return response;
    }

    let query = request.uri().query().unwrap_or("").to_string();
    let key = build_cache_key(snapshot.generation, &snapshot.etag, &path, &query);

    if let Some(entry) = cache.get(&key).await {
        #[cfg(feature = "metrics")]
        crate::metrics::record_cache_request("hit");
        tracing::debug!(key = %key, "cache HIT");
        let mut response = Response::new(Body::from(entry.body));
        *response.status_mut() = StatusCode::OK;
        for (name, value) in &entry.headers {
            if let (Ok(n), Ok(v)) = (HeaderName::from_str(name), HeaderValue::from_str(value)) {
                response.headers_mut().insert(n, v);
            }
        }
        response.headers_mut().insert(
            HeaderName::from_static("x-cache"),
            HeaderValue::from_static("HIT"),
        );
        return response;
    }

    #[cfg(feature = "metrics")]
    crate::metrics::record_cache_request("miss");
    tracing::debug!(key = %key, "cache MISS");
    let response = next.run(request).await;

    if response.status() == StatusCode::OK {
        let (parts, body) = response.into_parts();
        if body
            .size_hint()
            .upper()
            .is_none_or(|size| size > DEFAULT_MAX_ENTRY_BYTES as u64)
        {
            return Response::from_parts(parts, body);
        }
        match axum::body::to_bytes(body, DEFAULT_MAX_ENTRY_BYTES).await {
            Ok(bytes) => {
                let body_str = String::from_utf8_lossy(&bytes).into_owned();
                let headers: Vec<(String, String)> = parts
                    .headers
                    .iter()
                    .filter_map(|(name, value)| {
                        value
                            .to_str()
                            .ok()
                            .map(|v| (name.to_string(), v.to_string()))
                    })
                    .collect();
                let entry = CachedEntry {
                    headers,
                    body: body_str,
                };
                cache.set(&key, &entry, cache.ttl()).await;

                let mut rebuilt = Response::from_parts(parts, Body::from(bytes));
                rebuilt.headers_mut().insert(
                    HeaderName::from_static("x-cache"),
                    HeaderValue::from_static("MISS"),
                );
                rebuilt
            }
            Err(error) => {
                tracing::error!(%error, path = %path, "unable to read response for cache");
                crate::error::ApiError::Internal(anyhow::anyhow!("response cache read failed"))
                    .into_response()
            }
        }
    } else {
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn noop_always_returns_none() {
        let cache = Cache::noop();
        cache
            .set(
                "k",
                &CachedEntry {
                    headers: vec![],
                    body: "v".into(),
                },
                Duration::from_secs(60),
            )
            .await;
        assert!(cache.get("k").await.is_none());
    }

    #[tokio::test]
    async fn memory_miss_returns_none() {
        let cache = Cache::memory(Duration::from_secs(60));
        assert!(cache.get("missing").await.is_none());
    }

    #[tokio::test]
    async fn memory_stores_and_retrieves_entry() {
        let cache = Cache::memory(Duration::from_secs(60));
        let entry = CachedEntry {
            headers: vec![("content-type".into(), "application/json".into())],
            body: r#"{"ok":true}"#.into(),
        };
        cache.set("k", &entry, Duration::from_secs(60)).await;
        let got = cache.get("k").await.expect("should be Some");
        assert_eq!(got.body, r#"{"ok":true}"#);
        assert_eq!(got.headers[0].0, "content-type");
    }

    #[tokio::test]
    async fn memory_entry_expires() {
        let cache = Cache::memory(Duration::from_secs(60));
        let entry = CachedEntry {
            headers: vec![],
            body: "val".into(),
        };
        cache.set("k", &entry, Duration::from_millis(1)).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(cache.get("k").await.is_none());
    }

    #[test]
    fn build_cache_key_normalizes_query_order() {
        let k1 = build_cache_key(1, "etag1", "/api/v1/models", "b=2&a=1");
        let k2 = build_cache_key(1, "etag1", "/api/v1/models", "a=1&b=2");
        assert_eq!(k1, k2);
    }

    #[test]
    fn build_cache_key_differs_by_etag() {
        let k1 = build_cache_key(1, "etag1", "/api/v1/models", "");
        let k2 = build_cache_key(1, "etag2", "/api/v1/models", "");
        assert_ne!(k1, k2);
    }

    #[test]
    fn build_cache_key_differs_by_path() {
        let k1 = build_cache_key(1, "etag1", "/api/v1/models", "");
        let k2 = build_cache_key(1, "etag1", "/api/v1/providers", "");
        assert_ne!(k1, k2);
    }
}

use axum::{extract::MatchedPath, extract::Request, middleware::Next, response::Response};
use prometheus::{
    CounterVec, Encoder, HistogramOpts, HistogramVec, IntGauge, Opts, TextEncoder,
    register_counter_vec, register_histogram_vec, register_int_gauge,
};
use std::sync::OnceLock;

pub struct HttpMetrics {
    pub requests_total: CounterVec,
    pub request_duration_seconds: HistogramVec,
}

pub struct CatalogMetrics {
    pub models: IntGauge,
    pub providers: IntGauge,
    pub aliases: IntGauge,
    pub reloads_total: CounterVec,
    pub last_reload_timestamp_seconds: IntGauge,
}

pub struct CacheMetrics {
    pub requests_total: CounterVec,
}

pub struct RateLimitMetrics {
    pub events_total: CounterVec,
}

static HTTP: OnceLock<HttpMetrics> = OnceLock::new();
static CATALOG: OnceLock<CatalogMetrics> = OnceLock::new();
static CACHE: OnceLock<CacheMetrics> = OnceLock::new();
static RATE_LIMIT: OnceLock<RateLimitMetrics> = OnceLock::new();

pub fn init() {
    HTTP.get_or_init(|| HttpMetrics {
        requests_total: register_counter_vec!(
            Opts::new(
                "http_requests_total",
                "Total HTTP requests by method, path, and status"
            ),
            &["method", "path", "status"]
        )
        .expect("register http_requests_total"),
        request_duration_seconds: register_histogram_vec!(
            HistogramOpts::new(
                "http_request_duration_seconds",
                "HTTP request duration in seconds"
            )
            .buckets(vec![0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5]),
            &["method", "path"]
        )
        .expect("register http_request_duration_seconds"),
    });
    CATALOG.get_or_init(|| CatalogMetrics {
        models: register_int_gauge!("catalog_models_total", "Total models in the catalog")
            .expect("register catalog_models_total"),
        providers: register_int_gauge!("catalog_providers_total", "Total providers in the catalog")
            .expect("register catalog_providers_total"),
        aliases: register_int_gauge!("catalog_aliases_total", "Total aliases in the catalog")
            .expect("register catalog_aliases_total"),
        reloads_total: register_counter_vec!(
            Opts::new(
                "catalog_reloads_total",
                "Total catalog load and reload attempts by outcome"
            ),
            &["outcome"]
        )
        .expect("register catalog_reloads_total"),
        last_reload_timestamp_seconds: register_int_gauge!(
            "catalog_last_reload_timestamp_seconds",
            "Unix timestamp in seconds of the last successful catalog load or reload"
        )
        .expect("register catalog_last_reload_timestamp_seconds"),
    });
    CACHE.get_or_init(|| CacheMetrics {
        requests_total: register_counter_vec!(
            Opts::new(
                "cache_requests_total",
                "Total cache operations by result (hit, miss, error)"
            ),
            &["result"]
        )
        .expect("register cache_requests_total"),
    });
    RATE_LIMIT.get_or_init(|| RateLimitMetrics {
        events_total: register_counter_vec!(
            Opts::new(
                "rate_limit_events_total",
                "Total rate-limit decisions by outcome (allowed, limited, fallback)"
            ),
            &["outcome"]
        )
        .expect("register rate_limit_events_total"),
    });
}

pub fn set_catalog_counts(models: usize, providers: usize, aliases: usize) {
    if let Some(c) = CATALOG.get() {
        c.models.set(models as i64);
        c.providers.set(providers as i64);
        c.aliases.set(aliases as i64);
    }
}

pub fn record_cache_request(result: &str) {
    let label = match result {
        "hit" => "hit",
        "miss" => "miss",
        "error" => "error",
        _ => return,
    };
    if let Some(c) = CACHE.get() {
        c.requests_total.with_label_values(&[label]).inc();
    }
}

pub fn record_rate_limit_event(outcome: &str) {
    let label = match outcome {
        "allowed" => "allowed",
        "limited" => "limited",
        "fallback" => "fallback",
        _ => return,
    };
    if let Some(r) = RATE_LIMIT.get() {
        r.events_total.with_label_values(&[label]).inc();
    }
}

pub fn record_catalog_reload(success: bool) {
    if let Some(c) = CATALOG.get() {
        let outcome = if success { "success" } else { "failure" };
        c.reloads_total.with_label_values(&[outcome]).inc();
        if success {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            c.last_reload_timestamp_seconds.set(ts);
        }
    }
}

pub fn render() -> String {
    let encoder = TextEncoder::new();
    let mut buf = Vec::new();
    encoder
        .encode(&prometheus::gather(), &mut buf)
        .unwrap_or_default();
    String::from_utf8(buf).unwrap_or_default()
}

pub async fn record_request(req: Request, next: Next) -> Response {
    let method: &'static str = match req.method().as_str() {
        "GET" => "GET",
        "HEAD" => "HEAD",
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        "OPTIONS" => "OPTIONS",
        _ => "other",
    };
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "unmatched".to_string());

    let start = std::time::Instant::now();
    let response = next.run(req).await;
    let elapsed = start.elapsed().as_secs_f64();
    let status = response.status().as_u16().to_string();

    if let Some(m) = HTTP.get() {
        m.requests_total
            .with_label_values(&[method, &path, &status])
            .inc();
        m.request_duration_seconds
            .with_label_values(&[method, &path])
            .observe(elapsed);
    }

    response
}

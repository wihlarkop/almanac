use almanac_server::{
    cache::Cache,
    config::{CacheBackendKind, RateLimitBackend, ServerConfig},
    request::{MemoryRateLimiter, RateLimiter, RedisRateLimiter, enforce_rate_limit},
};
use anyhow::{Context, Result};
use axum::middleware;
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::sync::RwLock;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);
/// Deadline for the initial Redis connections. It covers all connection retries, so an unavailable
/// Redis cannot hold up startup. Reconnection after a successful start is not affected.
const REDIS_STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const RELOAD_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() -> Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .ok();
    dotenvy::dotenv().ok();
    init_tracing();

    #[cfg(feature = "metrics")]
    almanac_server::metrics::init();

    let config = ServerConfig::from_env()?;
    let bind_addr = config.bind_addr();
    let catalog_scope = config.catalog_scope()?;
    let data_dir = config.data_dir_path();

    tracing::info!(
        bind_addr = %bind_addr,
        data_dir = %data_dir.display(),
        "starting almanac server"
    );

    let app_state = almanac_server::state::load_state_with_scope(&data_dir, &catalog_scope)
        .with_context(|| format!("loading catalog from {}", data_dir.display()))?;
    tracing::info!(
        providers = app_state.providers.len(),
        models = app_state.models.len(),
        aliases = app_state.aliases.len(),
        etag = %app_state.etag,
        "catalog loaded"
    );
    #[cfg(feature = "metrics")]
    almanac_server::metrics::set_catalog_counts(
        app_state.models.len(),
        app_state.providers.len(),
        app_state.aliases.len(),
    );
    #[cfg(feature = "metrics")]
    almanac_server::metrics::record_catalog_reload(true);
    let shared = Arc::new(RwLock::new(Arc::new(
        almanac_server::state::CatalogSnapshot::initial(app_state),
    )));

    // Build optional Redis client shared by both rate limiter and cache.
    let redis_client = match &config.redis_url {
        Some(url) => match redis::Client::open(url.as_str()) {
            Ok(client) => {
                tracing::info!("redis client created");
                Some(client)
            }
            Err(err) => {
                tracing::warn!(%err, "failed to create redis client; falling back to in-memory backends");
                None
            }
        },
        None => {
            tracing::info!("REDIS_URL not set; using in-memory rate limiting and no caching");
            None
        }
    };

    // Connect concurrently so both backends together stay within one REDIS_STARTUP_TIMEOUT.
    let (cache, rate_limiter) = tokio::join!(
        build_cache(&config, redis_client.as_ref()),
        build_rate_limiter(&config, redis_client.as_ref()),
    );
    let cache = Arc::new(cache);

    #[cfg(unix)]
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    #[cfg(unix)]
    let reload_handle = {
        let shared_reload = Arc::clone(&shared);
        let data_dir_reload = data_dir.clone();
        let catalog_scope_reload = catalog_scope.clone();
        let (reload_tx, reload_rx) = std::sync::mpsc::sync_channel::<(
            std::path::PathBuf,
            almanac_server::scope::CatalogScope,
            tokio::sync::oneshot::Sender<anyhow::Result<almanac_server::state::AppState>>,
        )>(1);
        let worker = std::thread::Builder::new()
            .name("almanac-catalog-reload".into())
            .spawn(move || {
                while let Ok((data_dir, scope, result_tx)) = reload_rx.recv() {
                    if result_tx.is_closed() {
                        continue;
                    }
                    let result = almanac_server::state::load_state_with_scope(&data_dir, &scope);
                    let _ = result_tx.send(result);
                }
            })
            .context("unable to start catalog reload worker")?;
        // The worker is intentionally detached: filesystem loading cannot be forcibly stopped,
        // and joining it during shutdown could exceed the server's bounded drain deadline.
        drop(worker);
        let mut shutdown_rx = shutdown_rx;
        tokio::spawn(async move {
            use tokio::signal::unix::{SignalKind, signal};
            let mut stream = match signal(SignalKind::hangup()) {
                Ok(stream) => stream,
                Err(error) => {
                    tracing::error!(%error, "failed to install SIGHUP reload handler");
                    return;
                }
            };
            loop {
                tokio::select! {
                    biased;
                    _ = shutdown_rx.changed() => {
                        tracing::info!("stopping SIGHUP reload handler");
                        break;
                    }
                    signal = stream.recv() => {
                        if signal.is_none() {
                            break;
                        }
                    }
                }
                tracing::info!(
                    data_dir = %data_dir_reload.display(),
                    "SIGHUP received; reloading catalog"
                );
                let (result_tx, result_rx) = tokio::sync::oneshot::channel();
                match reload_tx.try_send((
                    data_dir_reload.clone(),
                    catalog_scope_reload.clone(),
                    result_tx,
                )) {
                    Ok(()) => {}
                    Err(std::sync::mpsc::TrySendError::Full(_)) => {
                        tracing::warn!("catalog reload worker busy; ignoring overlapping SIGHUP");
                        continue;
                    }
                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                        tracing::error!("catalog reload worker stopped");
                        break;
                    }
                }
                let reload_result = match tokio::time::timeout(Duration::from_secs(30), result_rx)
                    .await
                {
                    // Keep the whole cause chain: the outer context alone omits the parse error.
                    Ok(Ok(result)) => result.map_err(|error| format!("{error:#}")),
                    Ok(Err(_)) => Err("catalog reload worker exited without a result".into()),
                    Err(_) => {
                        #[cfg(feature = "metrics")]
                        almanac_server::metrics::record_catalog_reload(false);
                        tracing::error!(
                            "catalog reload exceeded 30 second deadline; preserving last-known-good snapshot"
                        );
                        continue;
                    }
                };
                match reload_result {
                    Ok(new_state) => {
                        let providers = new_state.providers.len();
                        let models = new_state.models.len();
                        let aliases = new_state.aliases.len();
                        let etag = new_state.etag.clone();
                        let _ = almanac_server::state::publish_snapshot(&shared_reload, new_state)
                            .await;
                        #[cfg(feature = "metrics")]
                        {
                            almanac_server::metrics::set_catalog_counts(models, providers, aliases);
                            almanac_server::metrics::record_catalog_reload(true);
                        }
                        tracing::info!(
                            providers,
                            models,
                            aliases,
                            etag = %etag,
                            "catalog reloaded"
                        );
                    }
                    Err(error) => {
                        #[cfg(feature = "metrics")]
                        almanac_server::metrics::record_catalog_reload(false);
                        tracing::error!(%error, "catalog reload failed; preserving last-known-good snapshot");
                    }
                }
            }
        })
    };

    let app = almanac_server::routes::router(Arc::clone(&shared), cache);
    let app = match rate_limiter {
        Some(limiter) => {
            let limiter = Arc::new(limiter);
            app.layer(middleware::from_fn(move |req, next| {
                let lim = Arc::clone(&limiter);
                async move { enforce_rate_limit(lim, req, next).await }
            }))
        }
        None => {
            tracing::info!("rate limiting disabled (RATE_LIMIT_RPS not set)");
            app
        }
    };

    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("binding listener on {}", bind_addr))?;
    tracing::info!(bind_addr = %bind_addr, "server listening");
    let (http_shutdown_tx, http_shutdown_rx) = tokio::sync::oneshot::channel();
    let server = async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = http_shutdown_rx.await;
        })
        .await
    };
    tokio::pin!(server);
    let server_result = tokio::select! {
        result = &mut server => result,
        _ = shutdown_signal() => {
            let _ = http_shutdown_tx.send(());
            match tokio::time::timeout(SHUTDOWN_TIMEOUT, &mut server).await {
                Ok(result) => result,
                Err(_) => {
                    tracing::warn!(timeout_secs = SHUTDOWN_TIMEOUT.as_secs(), "graceful HTTP drain timed out; stopping server");
                    Ok(())
                }
            }
        }
    };
    server_result?;
    #[cfg(unix)]
    {
        let _ = shutdown_tx.send(true);
        let reload_abort = reload_handle.abort_handle();
        if tokio::time::timeout(RELOAD_SHUTDOWN_TIMEOUT, reload_handle)
            .await
            .is_err()
        {
            reload_abort.abort();
            tracing::warn!(
                timeout_secs = RELOAD_SHUTDOWN_TIMEOUT.as_secs(),
                "catalog reload handler did not stop before deadline"
            );
        }
    }
    tracing::info!("server stopped");

    Ok(())
}

async fn build_cache(config: &ServerConfig, redis_client: Option<&redis::Client>) -> Cache {
    let ttl = Duration::from_secs(config.cache_ttl_secs);
    match config.cache_backend {
        CacheBackendKind::Redis => match redis_client {
            Some(client) => {
                match tokio::time::timeout(REDIS_STARTUP_TIMEOUT, client.get_connection_manager())
                    .await
                {
                    Ok(Ok(conn)) => {
                        tracing::info!(ttl_secs = config.cache_ttl_secs, "redis cache enabled");
                        Cache::redis(conn, ttl)
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "redis cache connection failed; caching disabled");
                        Cache::noop()
                    }
                    Err(_) => {
                        tracing::warn!(
                            timeout_secs = REDIS_STARTUP_TIMEOUT.as_secs(),
                            "redis cache connection timed out during startup; caching disabled"
                        );
                        Cache::noop()
                    }
                }
            }
            None => {
                tracing::warn!("CACHE_BACKEND=redis but REDIS_URL is not set; caching disabled");
                Cache::noop()
            }
        },
        CacheBackendKind::Memory => {
            tracing::info!(ttl_secs = config.cache_ttl_secs, "in-memory cache enabled");
            Cache::memory(ttl)
        }
        CacheBackendKind::None => {
            tracing::info!("caching disabled");
            Cache::noop()
        }
    }
}

async fn build_rate_limiter(
    config: &ServerConfig,
    redis_client: Option<&redis::Client>,
) -> Option<RateLimiter> {
    let rps = config.rate_limit_rps?;
    match config.rate_limit_backend {
        RateLimitBackend::Redis => match redis_client {
            Some(client) => match tokio::time::timeout(
                REDIS_STARTUP_TIMEOUT,
                RedisRateLimiter::new(client, rps, 1),
            )
            .await
            {
                Ok(Ok(limiter)) => {
                    tracing::info!(rps, "redis rate limiting enabled");
                    Some(RateLimiter::Redis(limiter))
                }
                Ok(Err(err)) => {
                    tracing::warn!(%err, rps, "redis rate limiter failed; falling back to memory");
                    Some(RateLimiter::Memory(MemoryRateLimiter::new(rps)))
                }
                Err(_) => {
                    tracing::warn!(
                        rps,
                        timeout_secs = REDIS_STARTUP_TIMEOUT.as_secs(),
                        "redis rate limiter connection timed out during startup; falling back to memory"
                    );
                    Some(RateLimiter::Memory(MemoryRateLimiter::new(rps)))
                }
            },
            None => {
                tracing::warn!(
                    rps,
                    "RATE_LIMIT_BACKEND=redis but REDIS_URL not set; falling back to memory"
                );
                Some(RateLimiter::Memory(MemoryRateLimiter::new(rps)))
            }
        },
        RateLimitBackend::Memory => {
            tracing::info!(rps, "in-memory rate limiting enabled");
            Some(RateLimiter::Memory(MemoryRateLimiter::new(rps)))
        }
    }
}

fn init_tracing() {
    // Startup and reload events come from this binary, whose log target is `server`.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("almanac_server=info,server=info,tower_http=warn"));

    let json = std::env::var("LOG_FORMAT").as_deref() == Ok("json");

    if json {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer().json())
            .init();
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .init();
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to install Ctrl+C shutdown handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};

        match signal(SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "failed to install SIGTERM shutdown handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("Ctrl+C received; shutting down"),
        _ = terminate => tracing::info!("SIGTERM received; shutting down"),
    }
}

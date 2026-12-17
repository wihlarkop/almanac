use crate::http_cache::{CachedRepresentation, ConditionalCache, ConditionalCacheKey};
use crate::model::ScrapedModel;
use crate::observation::ModelObservationBundle;
use crate::sources::{
    FollowLinkPolicy, ProviderMultiSourceReceipt, ProviderSourceAdapter, SourceCoverageClaim,
    SourceDescriptor, SourceDisposition, SourceOutcome, SourceResponse, SourceRunReceipt,
};
use crate::spider::{HtmlResponse, Spider};
use anyhow::Result;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// Hard upper bounds for one provider run. These caps intentionally favor a
/// partial receipt over unbounded discovery.
#[derive(Debug, Clone)]
pub struct CrawlLimits {
    pub max_requests: usize,
    pub max_pages: usize,
    pub max_depth: usize,
    pub max_response_bytes: usize,
    pub request_timeout: Duration,
    pub run_timeout: Duration,
    pub max_attempts: u8,
    pub min_retry_delay: Duration,
    pub max_retry_delay: Duration,
    pub cancellation: CancellationToken,
    #[cfg(test)]
    allow_private_hosts: bool,
}

impl Default for CrawlLimits {
    fn default() -> Self {
        Self {
            max_requests: 80,
            max_pages: 48,
            max_depth: 3,
            max_response_bytes: 8 * 1024 * 1024,
            request_timeout: Duration::from_secs(15),
            run_timeout: Duration::from_secs(120),
            max_attempts: 3,
            min_retry_delay: Duration::from_millis(250),
            max_retry_delay: Duration::from_secs(5),
            cancellation: CancellationToken::new(),
            #[cfg(test)]
            allow_private_hosts: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Complete,
    Partial,
    Failed,
    Blocked,
    NoDiscovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchOutcome {
    Fetched,
    NotModifiedCached,
    RedirectFollowed,
    NotRun,
    HttpError,
    NetworkError,
    RedirectBlocked,
    HostBlocked,
    PrivateAddress,
    BodyTooLarge,
    TimedOut,
    ParseError,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchReceipt {
    pub requested_url: String,
    pub final_url: Option<String>,
    pub status_code: Option<u16>,
    pub attempts: u8,
    pub bytes: usize,
    pub outcome: FetchOutcome,
    pub retry_after_seconds: Option<u64>,
    pub message: Option<String>,
}

/// A provider-run receipt is the authoritative outcome; an empty model list
/// alone never means that the source had no models.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunReceipt {
    pub provider: String,
    pub status: RunStatus,
    pub models: Vec<ScrapedModel>,
    pub fetches: Vec<FetchReceipt>,
    pub discovered: usize,
}

#[derive(Debug)]
struct Page {
    url: String,
    depth: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OriginCooldown {
    Until(tokio::time::Instant),
    Saturated,
}

impl OriginCooldown {
    fn later(self, other: Self) -> Self {
        match (self, other) {
            (Self::Saturated, _) | (_, Self::Saturated) => Self::Saturated,
            (Self::Until(a), Self::Until(b)) => Self::Until(a.max(b)),
        }
    }
}

enum PacingStatus {
    Ready,
    ExceedsBudget,
    Cancelled,
}

fn is_redirect_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    )
}

/// Compatibility entry point for existing callers. New integrations should
/// consume `run_spider_receipt` so blocked/partial/failed states remain visible.
pub async fn run_spider<S: Spider>(spider: S) -> Result<Vec<ScrapedModel>> {
    Ok(run_spider_receipt(spider, CrawlLimits::default())
        .await?
        .models)
}

pub async fn run_spider_receipt<S: Spider>(spider: S, limits: CrawlLimits) -> Result<RunReceipt> {
    let began = tokio::time::Instant::now();
    let starts = spider.start_urls();
    if limits.cancellation.is_cancelled() {
        return Ok(RunReceipt {
            provider: spider.name().to_string(),
            status: RunStatus::Failed,
            models: vec![],
            fetches: starts
                .iter()
                .map(|url| {
                    receipt(
                        url,
                        FetchOutcome::Cancelled,
                        0,
                        None,
                        Some("cancelled before DNS or fetch".into()),
                    )
                })
                .collect(),
            discovered: 0,
        });
    }
    if limits.max_requests == 0 || limits.max_pages == 0 || limits.run_timeout.is_zero() {
        return Ok(RunReceipt {
            provider: spider.name().to_string(),
            status: RunStatus::Partial,
            models: vec![],
            fetches: starts
                .iter()
                .map(|url| {
                    receipt(
                        url,
                        FetchOutcome::NotRun,
                        0,
                        None,
                        Some("request/page/time budget exhausted before DNS or fetch".into()),
                    )
                })
                .collect(),
            discovered: 0,
        });
    }
    let allowed_origins: HashSet<(String, u16)> = starts
        .iter()
        .filter_map(|u| Url::parse(u).ok())
        .filter(|u| {
            matches!(u.scheme(), "https" | "http")
                && u.username().is_empty()
                && u.password().is_none()
        })
        .filter_map(|u| {
            Some((
                u.host_str()?.to_ascii_lowercase(),
                u.port_or_known_default()?,
            ))
        })
        .collect();
    // Resolve once, reject non-public results, and pin those validated addresses
    // into reqwest. The URL host remains unchanged for Host and TLS SNI.
    let mut resolved_hosts = Vec::new();
    for (host, port) in &allowed_origins {
        let mut addresses: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
            vec![SocketAddr::new(ip, *port)]
        } else {
            let lookup = tokio::net::lookup_host((host.as_str(), *port));
            let remaining = limits.run_timeout.saturating_sub(began.elapsed());
            let lookup = tokio::select! {
                _ = limits.cancellation.cancelled() => None,
                result = tokio::time::timeout(remaining, lookup) => Some(result),
            };
            match lookup {
                Some(Ok(Ok(addresses))) => addresses.collect(),
                Some(Ok(Err(error))) => {
                    return Ok(RunReceipt {
                        provider: spider.name().to_string(),
                        status: RunStatus::Failed,
                        models: vec![],
                        discovered: 0,
                        fetches: starts
                            .iter()
                            .map(|url| {
                                receipt(
                                    url,
                                    FetchOutcome::NetworkError,
                                    0,
                                    None,
                                    Some(format!("DNS lookup failed: {error}")),
                                )
                            })
                            .collect(),
                    });
                }
                Some(Err(_)) => {
                    return Ok(RunReceipt {
                        provider: spider.name().to_string(),
                        status: RunStatus::Partial,
                        models: vec![],
                        discovered: 0,
                        fetches: starts
                            .iter()
                            .map(|url| {
                                receipt(
                                    url,
                                    FetchOutcome::TimedOut,
                                    0,
                                    None,
                                    Some("DNS lookup exceeded run budget".into()),
                                )
                            })
                            .collect(),
                    });
                }
                None => {
                    return Ok(RunReceipt {
                        provider: spider.name().to_string(),
                        status: RunStatus::Partial,
                        models: vec![],
                        discovered: 0,
                        fetches: starts
                            .iter()
                            .map(|url| {
                                receipt(
                                    url,
                                    FetchOutcome::Cancelled,
                                    0,
                                    None,
                                    Some("cancelled during DNS lookup".into()),
                                )
                            })
                            .collect(),
                    });
                }
            }
        };
        addresses.sort();
        addresses.dedup();
        if addresses.is_empty() || addresses.iter().any(|address| is_private(address.ip())) {
            #[cfg(not(test))]
            return Ok(RunReceipt {
                provider: spider.name().to_string(),
                status: RunStatus::Blocked,
                models: vec![],
                fetches: starts
                    .iter()
                    .map(|url| {
                        receipt(
                            url,
                            FetchOutcome::PrivateAddress,
                            0,
                            None,
                            Some("host resolved to a non-public address".into()),
                        )
                    })
                    .collect(),
                discovered: 0,
            });
            #[cfg(test)]
            if !limits.allow_private_hosts {
                return Ok(RunReceipt {
                    provider: spider.name().to_string(),
                    status: RunStatus::Blocked,
                    models: vec![],
                    fetches: starts
                        .iter()
                        .map(|url| {
                            receipt(
                                url,
                                FetchOutcome::PrivateAddress,
                                0,
                                None,
                                Some("host resolved to a non-public address".into()),
                            )
                        })
                        .collect(),
                    discovered: 0,
                });
            }
        }
        resolved_hosts.push((host.clone(), addresses));
    }
    let mut builder = reqwest::Client::builder()
        .user_agent("almanac-scraper/0.1")
        .timeout(limits.request_timeout)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    for (host, addresses) in &resolved_hosts {
        builder = builder.resolve_to_addrs(host, addresses);
    }
    let client = builder.build()?;
    let mut queue: VecDeque<Page> = starts
        .into_iter()
        .map(|url| Page { url, depth: 0 })
        .collect();
    let mut visited = HashSet::new();
    let mut models = Vec::new();
    let mut fetches = Vec::new();
    let mut requests = 0;
    let mut partial = false;
    let mut blocked = false;
    let origin_limiter = SharedOriginLimiter::new();
    while let Some(page) = queue.pop_front() {
        if visited.contains(&page.url) {
            continue;
        }
        if limits.cancellation.is_cancelled() {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::Cancelled,
                0,
                None,
                Some("cancelled before fetch".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::Cancelled,
                "cancelled before fetch",
            );
            break;
        }
        if began.elapsed() >= limits.run_timeout {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::NotRun,
                0,
                None,
                Some("run time budget exhausted before fetch".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::NotRun,
                "run time budget exhausted before fetch",
            );
            break;
        }
        if requests >= limits.max_requests || visited.len() >= limits.max_pages {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::NotRun,
                0,
                None,
                Some("request/page budget exhausted before fetch".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::NotRun,
                "request/page budget exhausted before fetch",
            );
            break;
        }
        visited.insert(page.url.clone());
        let parsed = match Url::parse(&page.url) {
            Ok(url)
                if (url.scheme() == "https" || url.scheme() == "http")
                    && url.username().is_empty()
                    && url.password().is_none() =>
            {
                url
            }
            _ => {
                blocked = true;
                partial = true;
                fetches.push(receipt(&page.url, FetchOutcome::HostBlocked, 0, None, None));
                continue;
            }
        };
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        let origin = (
            host.clone(),
            parsed.port_or_known_default().unwrap_or_default(),
        );
        if !allowed_origins.contains(&origin) {
            blocked = true;
            partial = true;
            fetches.push(receipt(&page.url, FetchOutcome::HostBlocked, 0, None, None));
            continue;
        }
        let mut req = client.get(parsed.clone());
        for (name, value) in spider.headers() {
            req = req.header(name, value);
        }
        let mut attempt: u8 = 0;
        let terminal: Option<FetchReceipt>;
        loop {
            attempt += 1;
            if requests >= limits.max_requests {
                partial = true;
                terminal = Some(receipt(
                    &page.url,
                    FetchOutcome::NotRun,
                    attempt.saturating_sub(1),
                    None,
                    Some("request budget exhausted".into()),
                ));
                break;
            }
            match origin_limiter
                .reserve_slot(&origin, limits.min_retry_delay, &limits, began)
                .await
            {
                PacingStatus::Ready => {}
                PacingStatus::ExceedsBudget => {
                    partial = true;
                    terminal = Some(receipt(
                        &page.url,
                        FetchOutcome::NotRun,
                        attempt.saturating_sub(1),
                        None,
                        Some("origin pacing exceeds remaining run budget".into()),
                    ));
                    break;
                }
                PacingStatus::Cancelled => {
                    partial = true;
                    terminal = Some(receipt(
                        &page.url,
                        FetchOutcome::Cancelled,
                        attempt.saturating_sub(1),
                        None,
                        Some("cancelled during origin pacing".into()),
                    ));
                    break;
                }
            }
            requests += 1;
            let left = limits.run_timeout.saturating_sub(began.elapsed());
            if left.is_zero() {
                terminal = Some(receipt(
                    &page.url,
                    FetchOutcome::TimedOut,
                    attempt,
                    None,
                    None,
                ));
                break;
            }
            let send_result = tokio::select! {
                _ = limits.cancellation.cancelled() => None,
                result = tokio::time::timeout(left, req.try_clone().expect("GET request is cloneable").send()) => Some(result),
            };
            let Some(send_result) = send_result else {
                partial = true;
                terminal = Some(receipt(
                    &page.url,
                    FetchOutcome::Cancelled,
                    attempt,
                    None,
                    Some("cancelled during request".into()),
                ));
                break;
            };
            match send_result {
                Err(_) => {
                    terminal = Some(receipt(
                        &page.url,
                        FetchOutcome::TimedOut,
                        attempt,
                        None,
                        None,
                    ));
                    break;
                }
                Ok(Err(error)) => {
                    let outcome = if error.is_timeout() {
                        FetchOutcome::TimedOut
                    } else {
                        FetchOutcome::NetworkError
                    };
                    if attempt < limits.max_attempts {
                        if !retry_delay(attempt, None, &limits, began).await {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                if limits.cancellation.is_cancelled() {
                                    FetchOutcome::Cancelled
                                } else {
                                    outcome
                                },
                                attempt,
                                None,
                                Some(if limits.cancellation.is_cancelled() {
                                    "cancelled during retry delay".into()
                                } else {
                                    "retry delay exceeded remaining run budget".into()
                                }),
                            ));
                            break;
                        }
                        continue;
                    }
                    terminal = Some(receipt(
                        &page.url,
                        outcome,
                        attempt,
                        None,
                        Some(error.to_string()),
                    ));
                    break;
                }
                Ok(Ok(response)) => {
                    let status = response.status();
                    if status == StatusCode::NOT_MODIFIED {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::HttpError,
                            attempt,
                            Some(status),
                            Some(
                                "received unexpected 304 Not Modified without conditional cache"
                                    .into(),
                            ),
                        ));
                        break;
                    }
                    if is_redirect_status(status) {
                        let location = response
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|v| v.to_str().ok());
                        let target = location.and_then(|v| parsed.join(v).ok());
                        if target.as_ref().is_some_and(|target| {
                            target.username().is_empty()
                                && target.password().is_none()
                                && target.host_str().is_some_and(|h| {
                                    allowed_origins.contains(&(
                                        h.to_ascii_lowercase(),
                                        target.port_or_known_default().unwrap_or_default(),
                                    ))
                                })
                        }) {
                            let target = target.unwrap();
                            if target.scheme() != "https" && target.scheme() != "http" {
                                blocked = true;
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::RedirectBlocked,
                                    attempt,
                                    Some(status),
                                    None,
                                ));
                                break;
                            }
                            if page.depth >= limits.max_depth {
                                partial = true;
                                fetches.push(receipt(
                                    target.as_str(),
                                    FetchOutcome::NotRun,
                                    0,
                                    None,
                                    Some("redirect target omitted at depth limit".into()),
                                ));
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::RedirectBlocked,
                                    attempt,
                                    Some(status),
                                    Some("redirect depth limit".into()),
                                ));
                                break;
                            }
                            if visited.contains(target.as_str()) {
                                partial = true;
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::RedirectBlocked,
                                    attempt,
                                    Some(status),
                                    Some("redirect loop detected".into()),
                                ));
                                break;
                            }
                            queue.push_back(Page {
                                url: target.to_string(),
                                depth: page.depth + 1,
                            });
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::RedirectFollowed,
                                attempt,
                                Some(status),
                                None,
                            ));
                            break;
                        }
                        blocked = true;
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::RedirectBlocked,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }
                    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                        let retry_after = response
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok())
                            .and_then(parse_retry_after);
                        let mut r = receipt(
                            &page.url,
                            FetchOutcome::HttpError,
                            attempt,
                            Some(status),
                            None,
                        );
                        r.retry_after_seconds = retry_after;
                        if let Some(seconds) = retry_after {
                            let delay = Duration::from_secs(seconds);
                            origin_limiter.extend_cooldown(
                                &origin,
                                tokio::time::Instant::now(),
                                delay,
                            );
                        }
                        if attempt >= limits.max_attempts {
                            terminal = Some(r);
                            break;
                        }
                        if !retry_delay(attempt, retry_after, &limits, began).await {
                            partial = true;
                            if limits.cancellation.is_cancelled() {
                                r.outcome = FetchOutcome::Cancelled;
                                r.message = Some("cancelled during retry delay".into());
                            } else {
                                r.message = Some("Retry-After exceeds remaining run budget".into());
                            }
                            terminal = Some(r);
                            break;
                        }
                        continue;
                    }
                    if !status.is_success() {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::HttpError,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }
                    if response
                        .content_length()
                        .is_some_and(|n| n as usize > limits.max_response_bytes)
                    {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::BodyTooLarge,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }
                    let final_url = response.url().to_string();
                    let mut response = response;
                    let mut bytes = Vec::new();
                    let mut too_large = false;
                    let mut body_error = None;
                    let mut body_timed_out = false;
                    let mut body_cancelled = false;
                    loop {
                        let remaining = limits.run_timeout.saturating_sub(began.elapsed());
                        let chunk_result = tokio::select! {
                            _ = limits.cancellation.cancelled() => None,
                            result = tokio::time::timeout(remaining, response.chunk()) => Some(result),
                        };
                        let Some(chunk_result) = chunk_result else {
                            body_cancelled = true;
                            break;
                        };
                        match chunk_result {
                            Err(_) => {
                                body_timed_out = true;
                                break;
                            }
                            Ok(Ok(Some(chunk)))
                                if bytes.len() + chunk.len() <= limits.max_response_bytes =>
                            {
                                bytes.extend_from_slice(&chunk)
                            }
                            Ok(Ok(Some(_))) => {
                                too_large = true;
                                break;
                            }
                            Ok(Ok(None)) => break,
                            Ok(Err(error)) => {
                                body_error = Some(error.to_string());
                                break;
                            }
                        }
                    }
                    if body_cancelled {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::Cancelled,
                            attempt,
                            Some(status),
                            Some("cancelled while reading response".into()),
                        ));
                        break;
                    }
                    if body_timed_out {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::TimedOut,
                            attempt,
                            Some(status),
                            Some("body read exceeded run budget".into()),
                        ));
                        break;
                    }
                    if let Some(error) = body_error {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::NetworkError,
                            attempt,
                            Some(status),
                            Some(error),
                        ));
                        break;
                    }
                    if too_large {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::BodyTooLarge,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }
                    let body = String::from_utf8_lossy(&bytes).into_owned();
                    let response = HtmlResponse {
                        url: &final_url,
                        body: &body,
                    };
                    let remaining = limits.run_timeout.saturating_sub(began.elapsed());
                    let parse_result = tokio::select! {
                        _ = limits.cancellation.cancelled() => None,
                        result = tokio::time::timeout(remaining, spider.scrape(&response)) => Some(result),
                    };
                    let Some(parse_result) = parse_result else {
                        partial = true;
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::Cancelled,
                            attempt,
                            Some(status),
                            Some("cancelled during extraction".into()),
                        ));
                        break;
                    };
                    match parse_result {
                        Err(_) => {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::TimedOut,
                                attempt,
                                Some(status),
                                None,
                            ));
                        }
                        Ok(Ok(output)) => {
                            models.extend(output.items);
                            for url in output.follow_urls {
                                if page.depth < limits.max_depth {
                                    queue.push_back(Page {
                                        url,
                                        depth: page.depth + 1,
                                    });
                                } else {
                                    partial = true;
                                    fetches.push(receipt(
                                        &url,
                                        FetchOutcome::NotRun,
                                        0,
                                        None,
                                        Some("follow URL omitted at depth limit".into()),
                                    ));
                                }
                            }
                            let mut r = receipt(
                                &page.url,
                                FetchOutcome::Fetched,
                                attempt,
                                Some(status),
                                None,
                            );
                            r.final_url = Some(final_url);
                            r.bytes = bytes.len();
                            terminal = Some(r);
                        }
                        Ok(Err(error)) => {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::ParseError,
                                attempt,
                                Some(status),
                                Some(error.to_string()),
                            ));
                        }
                    }
                    break;
                }
            }
        }
        if let Some(r) = terminal {
            if !matches!(
                r.outcome,
                FetchOutcome::Fetched | FetchOutcome::RedirectFollowed
            ) {
                partial = true;
            }
            fetches.push(r);
        }
    }
    let any_success = fetches.iter().any(|f| f.outcome == FetchOutcome::Fetched);
    let status = if blocked && !any_success {
        RunStatus::Blocked
    } else if !any_success {
        RunStatus::Failed
    } else if partial {
        RunStatus::Partial
    } else if fetches.is_empty() {
        RunStatus::Failed
    } else if models.is_empty() {
        RunStatus::NoDiscovery
    } else {
        RunStatus::Complete
    };
    Ok(RunReceipt {
        provider: spider.name().to_string(),
        status,
        discovered: models.len(),
        models,
        fetches,
    })
}

fn record_unresolved(
    receipts: &mut Vec<FetchReceipt>,
    queue: &mut VecDeque<Page>,
    outcome: FetchOutcome,
    message: &str,
) {
    for page in queue.drain(..) {
        receipts.push(receipt(
            &page.url,
            outcome.clone(),
            0,
            None,
            Some(message.to_string()),
        ));
    }
}

fn receipt(
    url: &str,
    outcome: FetchOutcome,
    attempts: u8,
    status: Option<StatusCode>,
    message: Option<String>,
) -> FetchReceipt {
    FetchReceipt {
        requested_url: url.to_string(),
        final_url: None,
        status_code: status.map(|s| s.as_u16()),
        attempts,
        bytes: 0,
        outcome,
        retry_after_seconds: None,
        message,
    }
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            let in_cidr = |network: [u8; 4], mask: u8| {
                let bits = u32::from_be_bytes(octets);
                let net = u32::from_be_bytes(network);
                let mask = if mask == 0 {
                    0
                } else {
                    u32::MAX << (32 - mask)
                };
                bits & mask == net & mask
            };
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.octets()[0] == 0
                || ip.octets()[0] >= 224
                || in_cidr([100, 64, 0, 0], 10)
                || in_cidr([192, 0, 0, 0], 24)
                || in_cidr([192, 0, 2, 0], 24)
                || in_cidr([198, 18, 0, 0], 15)
                || in_cidr([198, 51, 100, 0], 24)
                || in_cidr([203, 0, 113, 0], 24)
        }
        IpAddr::V6(ip) => {
            let octets = ip.octets();
            octets[0] & 0xe0 != 0x20
                || (octets[0] == 0x20
                    && octets[1] == 0x01
                    && octets[2] == 0x0d
                    && octets[3] == 0xb8)
                || ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.to_ipv4_mapped().is_some_and(|v4| is_private(v4.into()))
        }
    }
}

async fn retry_delay(
    attempt: u8,
    retry_after: Option<u64>,
    limits: &CrawlLimits,
    began: tokio::time::Instant,
) -> bool {
    let delay = retry_after.map(Duration::from_secs).unwrap_or_else(|| {
        limits
            .min_retry_delay
            .saturating_mul(2u32.saturating_pow(attempt.saturating_sub(1) as u32))
    });
    let remaining = limits.run_timeout.saturating_sub(began.elapsed());
    if delay > limits.max_retry_delay || delay >= remaining {
        return false;
    }
    let Some(until) = tokio::time::Instant::now().checked_add(delay) else {
        return false;
    };
    tokio::select! {
        _ = limits.cancellation.cancelled() => false,
        _ = tokio::time::sleep_until(until) => true,
    }
}

fn parse_retry_after(value: &str) -> Option<u64> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return value.parse::<u64>().ok();
    }
    let retry_at = httpdate::parse_http_date(value).ok()?;
    retry_at
        .duration_since(std::time::SystemTime::now())
        .ok()
        .map(|delay| {
            delay
                .as_secs()
                .saturating_add(u64::from(delay.subsec_nanos() > 0))
        })
}

#[derive(Debug, Clone, Copy)]
struct OriginDispatchState {
    next_dispatch_at: OriginCooldown,
    cooldown_until: OriginCooldown,
}

#[derive(Debug)]
struct OriginLimiterEntry {
    gate: Mutex<()>,
    cooldown: StdMutex<OriginDispatchState>,
}

enum GateDecision {
    DispatchReady,
    SleepUntil(tokio::time::Instant),
    Done(PacingStatus),
}

type OriginLimiterMap = HashMap<(String, u16), Arc<OriginLimiterEntry>>;

/// Cross-provider shared per-origin pacing and cooldown table for bounded concurrent scraping.
#[derive(Debug, Clone, Default)]
pub struct SharedOriginLimiter {
    origins: Arc<StdMutex<OriginLimiterMap>>,
}

impl SharedOriginLimiter {
    /// Creates a new empty cross-provider origin limiter.
    pub fn new() -> Self {
        Self::default()
    }

    fn entry_for(&self, origin: &(String, u16)) -> Arc<OriginLimiterEntry> {
        let mut map = self
            .origins
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = map.get(origin) {
            return Arc::clone(entry);
        }
        let now = tokio::time::Instant::now();
        let entry = Arc::new(OriginLimiterEntry {
            gate: Mutex::new(()),
            cooldown: StdMutex::new(OriginDispatchState {
                next_dispatch_at: OriginCooldown::Until(now),
                cooldown_until: OriginCooldown::Until(now),
            }),
        });
        map.insert(origin.clone(), Arc::clone(&entry));
        entry
    }

    /// Serializes per-origin dispatch via `entry.gate` while reading and stamping
    /// actual dispatch timing under `entry.cooldown`.
    async fn reserve_slot(
        &self,
        origin: &(String, u16),
        min_delay: Duration,
        limits: &CrawlLimits,
        began: tokio::time::Instant,
    ) -> PacingStatus {
        if limits.cancellation.is_cancelled() {
            return PacingStatus::Cancelled;
        }
        let remaining = limits.run_timeout.saturating_sub(began.elapsed());
        if remaining.is_zero() {
            return PacingStatus::ExceedsBudget;
        }

        let entry = self.entry_for(origin);
        let _gate_guard = tokio::select! {
            biased;
            _ = limits.cancellation.cancelled() => return PacingStatus::Cancelled,
            _ = tokio::time::sleep(remaining) => return PacingStatus::ExceedsBudget,
            guard = entry.gate.lock() => guard,
        };

        loop {
            if limits.cancellation.is_cancelled() {
                return PacingStatus::Cancelled;
            }

            let decision = {
                let mut state = entry
                    .cooldown
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let effective = state.next_dispatch_at.later(state.cooldown_until);
                match effective {
                    OriginCooldown::Saturated => GateDecision::Done(PacingStatus::ExceedsBudget),
                    OriginCooldown::Until(ready_at) => {
                        let now = tokio::time::Instant::now();
                        if now >= ready_at {
                            state.next_dispatch_at = match now.checked_add(min_delay) {
                                Some(until) => OriginCooldown::Until(until),
                                None => OriginCooldown::Saturated,
                            };
                            GateDecision::DispatchReady
                        } else {
                            let delay = ready_at.saturating_duration_since(now);
                            let rem = limits.run_timeout.saturating_sub(began.elapsed());
                            if delay >= rem {
                                GateDecision::Done(PacingStatus::ExceedsBudget)
                            } else {
                                GateDecision::SleepUntil(ready_at)
                            }
                        }
                    }
                }
            };

            match decision {
                GateDecision::DispatchReady => return PacingStatus::Ready,
                GateDecision::Done(status) => return status,
                GateDecision::SleepUntil(ready_at) => {
                    tokio::select! {
                        biased;
                        _ = limits.cancellation.cancelled() => return PacingStatus::Cancelled,
                        _ = tokio::time::sleep_until(ready_at) => {}
                    }
                }
            }
        }
    }

    /// Extends the per-origin cooldown (for example from a `Retry-After` response),
    /// advancing both `cooldown_until` and `next_dispatch_at` without touching `gate`.
    fn extend_cooldown(&self, origin: &(String, u16), now: tokio::time::Instant, delay: Duration) {
        let candidate = match now.checked_add(delay) {
            Some(until) => OriginCooldown::Until(until),
            None => OriginCooldown::Saturated,
        };
        let entry = self.entry_for(origin);
        let mut state = entry
            .cooldown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.cooldown_until = state.cooldown_until.later(candidate);
        state.next_dispatch_at = state.next_dispatch_at.later(candidate);
    }
}

struct AdapterRunState {
    began: tokio::time::Instant,
    origin_limiter: SharedOriginLimiter,
    resolved_clients: HashMap<(String, u16), reqwest::Client>,
    aggregate_requests: usize,
    aggregate_pages: usize,
}

/// Executes a multi-source [`ProviderSourceAdapter`] under one shared
/// [`CrawlLimits`] budget, one shared origin cooldown table, strict
/// `allowed_hosts` / SSRF / DNS pinning, and optional conditional HTTP caching.
pub async fn run_provider_adapter<A: ProviderSourceAdapter>(
    adapter: &A,
    limits: CrawlLimits,
    cache: Option<&dyn ConditionalCache>,
) -> Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)> {
    run_provider_adapter_with_origins(adapter, limits, cache, None).await
}

/// Executes a multi-source [`ProviderSourceAdapter`] while sharing per-origin
/// rate-limit/Retry-After cooldowns across concurrent provider tasks.
pub async fn run_provider_adapter_with_origins<A: ProviderSourceAdapter>(
    adapter: &A,
    limits: CrawlLimits,
    cache: Option<&dyn ConditionalCache>,
    shared_origins: Option<SharedOriginLimiter>,
) -> Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)> {
    let sources = adapter.sources();
    let mut state = AdapterRunState {
        began: tokio::time::Instant::now(),
        origin_limiter: shared_origins.unwrap_or_default(),
        resolved_clients: HashMap::new(),
        aggregate_requests: 0,
        aggregate_pages: 0,
    };
    let mut source_receipts = Vec::with_capacity(sources.len());
    let mut all_observations = Vec::new();

    for source in &sources {
        let (receipt, observations) =
            run_single_source(adapter, source, &limits, cache, &mut state).await?;
        source_receipts.push(receipt);
        all_observations.extend(observations);
    }

    let multi_receipt = ProviderMultiSourceReceipt::from_sources(
        adapter.provider_id(),
        source_receipts,
        all_observations.len(),
    );
    Ok((multi_receipt, all_observations))
}

async fn run_single_source<A: ProviderSourceAdapter>(
    adapter: &A,
    source: &SourceDescriptor,
    limits: &CrawlLimits,
    cache: Option<&dyn ConditionalCache>,
    state: &mut AdapterRunState,
) -> Result<(SourceRunReceipt, Vec<ModelObservationBundle>)> {
    let source_retrieved_at = now_rfc3339()?;

    match &source.disposition {
        SourceDisposition::Unsupported { reason } => {
            return Ok((
                build_source_receipt(
                    source,
                    SourceOutcome::Unsupported,
                    SourceCoverageClaim::Unverified,
                    source_retrieved_at,
                    Vec::new(),
                    0,
                    Vec::new(),
                    Some(reason.clone()),
                ),
                Vec::new(),
            ));
        }
        SourceDisposition::BlockedByPolicy { reason } => {
            return Ok((
                build_source_receipt(
                    source,
                    SourceOutcome::Blocked,
                    SourceCoverageClaim::Unverified,
                    source_retrieved_at,
                    Vec::new(),
                    0,
                    Vec::new(),
                    Some(reason.clone()),
                ),
                Vec::new(),
            ));
        }
        SourceDisposition::Active => {}
    }

    let start_parsed = match Url::parse(&source.url) {
        Ok(url)
            if matches!(url.scheme(), "https" | "http")
                && url.username().is_empty()
                && url.password().is_none() =>
        {
            url
        }
        _ => {
            let msg = format!(
                "source URL is invalid, embeds credentials, or uses unsupported scheme: {}",
                source.url
            );
            return Ok((
                build_source_receipt(
                    source,
                    SourceOutcome::Blocked,
                    SourceCoverageClaim::Unverified,
                    source_retrieved_at,
                    vec![receipt(
                        &source.url,
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some(msg.clone()),
                    )],
                    0,
                    Vec::new(),
                    Some(msg),
                ),
                Vec::new(),
            ));
        }
    };

    let Some(start_host) = normalized_url_host(&start_parsed) else {
        let msg = format!("source URL has no host: {}", source.url);
        return Ok((
            build_source_receipt(
                source,
                SourceOutcome::Blocked,
                SourceCoverageClaim::Unverified,
                source_retrieved_at,
                vec![receipt(
                    &source.url,
                    FetchOutcome::HostBlocked,
                    0,
                    None,
                    Some(msg.clone()),
                )],
                0,
                Vec::new(),
                Some(msg),
            ),
            Vec::new(),
        ));
    };
    let Some(start_port) = start_parsed.port_or_known_default() else {
        let msg = format!("source URL has no known port: {}", source.url);
        return Ok((
            build_source_receipt(
                source,
                SourceOutcome::Blocked,
                SourceCoverageClaim::Unverified,
                source_retrieved_at,
                vec![receipt(
                    &source.url,
                    FetchOutcome::HostBlocked,
                    0,
                    None,
                    Some(msg.clone()),
                )],
                0,
                Vec::new(),
                Some(msg),
            ),
            Vec::new(),
        ));
    };

    let allowed_hosts = effective_allowed_hosts(&source.allowed_hosts, &start_host);
    if !allowed_hosts.contains(&start_host) {
        let msg = format!("source URL host '{start_host}' is not in allowed_hosts");
        return Ok((
            build_source_receipt(
                source,
                SourceOutcome::Blocked,
                SourceCoverageClaim::Unverified,
                source_retrieved_at,
                vec![receipt(
                    &source.url,
                    FetchOutcome::HostBlocked,
                    0,
                    None,
                    Some(msg.clone()),
                )],
                0,
                Vec::new(),
                Some(msg),
            ),
            Vec::new(),
        ));
    }

    if limits.cancellation.is_cancelled() {
        let msg = "cancelled before DNS or fetch".to_string();
        return Ok((
            build_source_receipt(
                source,
                SourceOutcome::NotRun,
                SourceCoverageClaim::Unverified,
                source_retrieved_at,
                vec![receipt(
                    &source.url,
                    FetchOutcome::Cancelled,
                    0,
                    None,
                    Some(msg.clone()),
                )],
                0,
                Vec::new(),
                Some(msg),
            ),
            Vec::new(),
        ));
    }

    if limits.max_requests == 0
        || limits.max_pages == 0
        || limits.run_timeout.is_zero()
        || state.aggregate_requests >= limits.max_requests
        || state.aggregate_pages >= limits.max_pages
        || state.began.elapsed() >= limits.run_timeout
    {
        let msg = "request/page/time budget exhausted before DNS or fetch".to_string();
        return Ok((
            build_source_receipt(
                source,
                SourceOutcome::NotRun,
                SourceCoverageClaim::Unverified,
                source_retrieved_at,
                vec![receipt(
                    &source.url,
                    FetchOutcome::NotRun,
                    0,
                    None,
                    Some(msg.clone()),
                )],
                0,
                Vec::new(),
                Some(msg),
            ),
            Vec::new(),
        ));
    }

    let start_origin = (start_host, start_port);
    let start_scheme = start_parsed.scheme().to_string();
    let mut start_url_clean = start_parsed.clone();
    start_url_clean.set_fragment(None);
    let mut queue: VecDeque<Page> = VecDeque::from([Page {
        url: source.url.clone(),
        depth: 0,
    }]);
    let mut visited: HashSet<String> = HashSet::new();
    let mut enqueued_urls: HashSet<String> = HashSet::from([start_url_clean.to_string()]);
    let mut fetches: Vec<FetchReceipt> = Vec::new();
    let mut observations: Vec<ModelObservationBundle> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut coverage_claims: Vec<SourceCoverageClaim> = Vec::new();
    let mut partial = false;
    let mut blocked = false;
    let mut source_pages_started: usize = 0;
    let mut follow_urls_enqueued: usize = 0;

    while let Some(page) = queue.pop_front() {
        if visited.contains(&page.url) {
            continue;
        }
        if limits.cancellation.is_cancelled() {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::Cancelled,
                0,
                None,
                Some("cancelled before fetch".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::Cancelled,
                "cancelled before fetch",
            );
            break;
        }
        if state.began.elapsed() >= limits.run_timeout {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::NotRun,
                0,
                None,
                Some("run time budget exhausted before fetch".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::NotRun,
                "run time budget exhausted before fetch",
            );
            break;
        }
        if state.aggregate_requests >= limits.max_requests
            || state.aggregate_pages >= limits.max_pages
        {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::NotRun,
                0,
                None,
                Some("request/page budget exhausted before fetch".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::NotRun,
                "request/page budget exhausted before fetch",
            );
            break;
        }
        if let FollowLinkPolicy::PaginationNextLink { max_pages } = source.follow_policy
            && source_pages_started >= max_pages
        {
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::NotRun,
                0,
                None,
                Some("source pagination max_pages budget exhausted".into()),
            ));
            record_unresolved(
                &mut fetches,
                &mut queue,
                FetchOutcome::NotRun,
                "source pagination max_pages budget exhausted",
            );
            break;
        }

        let parsed = match Url::parse(&page.url) {
            Ok(url)
                if matches!(url.scheme(), "https" | "http")
                    && url.username().is_empty()
                    && url.password().is_none() =>
            {
                url
            }
            _ => {
                blocked = true;
                partial = true;
                fetches.push(receipt(
                    &page.url,
                    FetchOutcome::HostBlocked,
                    0,
                    None,
                    Some("invalid URL, embedded credentials, or unsupported scheme".into()),
                ));
                continue;
            }
        };
        let Some(host) = normalized_url_host(&parsed) else {
            blocked = true;
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::HostBlocked,
                0,
                None,
                Some("URL has no host".into()),
            ));
            continue;
        };
        let Some(port) = parsed.port_or_known_default() else {
            blocked = true;
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::HostBlocked,
                0,
                None,
                Some("URL has no known port".into()),
            ));
            continue;
        };
        if !allowed_hosts.contains(&host) {
            blocked = true;
            partial = true;
            fetches.push(receipt(
                &page.url,
                FetchOutcome::HostBlocked,
                0,
                None,
                Some(format!("host '{host}' is not in allowed_hosts")),
            ));
            continue;
        }

        let mut parsed_no_fragment = parsed.clone();
        parsed_no_fragment.set_fragment(None);
        visited.insert(parsed_no_fragment.to_string());
        state.aggregate_pages += 1;
        source_pages_started += 1;

        let origin = (host.clone(), port);
        let client =
            match ensure_pinned_client(&mut state.resolved_clients, &origin, limits, state.began)
                .await
            {
                Ok(client) => client,
                Err(PinnedClientError::PrivateAddress) => {
                    blocked = true;
                    partial = true;
                    fetches.push(receipt(
                        &page.url,
                        FetchOutcome::PrivateAddress,
                        0,
                        None,
                        Some("host resolved to a non-public address".into()),
                    ));
                    continue;
                }
                Err(PinnedClientError::Network(msg)) => {
                    partial = true;
                    fetches.push(receipt(
                        &page.url,
                        FetchOutcome::NetworkError,
                        0,
                        None,
                        Some(msg),
                    ));
                    continue;
                }
                Err(PinnedClientError::TimedOut) => {
                    partial = true;
                    fetches.push(receipt(
                        &page.url,
                        FetchOutcome::TimedOut,
                        0,
                        None,
                        Some("DNS lookup exceeded run budget".into()),
                    ));
                    continue;
                }
                Err(PinnedClientError::Cancelled) => {
                    partial = true;
                    fetches.push(receipt(
                        &page.url,
                        FetchOutcome::Cancelled,
                        0,
                        None,
                        Some("cancelled during DNS lookup".into()),
                    ));
                    record_unresolved(
                        &mut fetches,
                        &mut queue,
                        FetchOutcome::Cancelled,
                        "cancelled during DNS lookup",
                    );
                    break;
                }
            };

        let cache_key = ConditionalCacheKey::from_source(source, parsed.as_str());
        let cached_before = if let Some(cache) = cache {
            match cache.load(&cache_key) {
                Ok(found) => found,
                Err(err) => {
                    warnings.push(format!(
                        "rejected invalid or untrusted conditional cache entry for {}: {err}",
                        parsed
                    ));
                    None
                }
            }
        } else {
            None
        };

        let mut req = client.get(parsed.clone());
        let same_origin_as_start = (parsed.scheme(), host.as_str(), port)
            == (
                start_scheme.as_str(),
                start_origin.0.as_str(),
                start_origin.1,
            );
        for (name, value) in &source.request_headers {
            if !same_origin_as_start && is_sensitive_auth_header(name) {
                continue;
            }
            req = req.header(name, value);
        }
        let mut sent_conditional_headers = false;
        if let Some(ref cached) = cached_before {
            if let Some(ref etag) = cached.etag
                && let Ok(hv) = reqwest::header::HeaderValue::from_str(etag)
            {
                req = req.header(reqwest::header::IF_NONE_MATCH, hv);
                sent_conditional_headers = true;
            }
            if let Some(ref last_modified) = cached.last_modified
                && let Ok(hv) = reqwest::header::HeaderValue::from_str(last_modified)
            {
                req = req.header(reqwest::header::IF_MODIFIED_SINCE, hv);
                sent_conditional_headers = true;
            }
        }

        let mut attempt: u8 = 0;
        let terminal: Option<FetchReceipt>;
        loop {
            attempt += 1;
            if state.aggregate_requests >= limits.max_requests {
                partial = true;
                terminal = Some(receipt(
                    &page.url,
                    FetchOutcome::NotRun,
                    attempt.saturating_sub(1),
                    None,
                    Some("request budget exhausted".into()),
                ));
                break;
            }
            match state
                .origin_limiter
                .reserve_slot(&origin, limits.min_retry_delay, limits, state.began)
                .await
            {
                PacingStatus::Ready => {}
                PacingStatus::ExceedsBudget => {
                    partial = true;
                    terminal = Some(receipt(
                        &page.url,
                        FetchOutcome::NotRun,
                        attempt.saturating_sub(1),
                        None,
                        Some("origin pacing exceeds remaining run budget".into()),
                    ));
                    break;
                }
                PacingStatus::Cancelled => {
                    partial = true;
                    terminal = Some(receipt(
                        &page.url,
                        FetchOutcome::Cancelled,
                        attempt.saturating_sub(1),
                        None,
                        Some("cancelled during origin pacing".into()),
                    ));
                    break;
                }
            }
            state.aggregate_requests += 1;
            let left = limits.run_timeout.saturating_sub(state.began.elapsed());
            if left.is_zero() {
                terminal = Some(receipt(
                    &page.url,
                    FetchOutcome::TimedOut,
                    attempt,
                    None,
                    None,
                ));
                break;
            }
            let send_result = tokio::select! {
                _ = limits.cancellation.cancelled() => None,
                result = tokio::time::timeout(left, req.try_clone().expect("GET request is cloneable").send()) => Some(result),
            };
            let Some(send_result) = send_result else {
                partial = true;
                terminal = Some(receipt(
                    &page.url,
                    FetchOutcome::Cancelled,
                    attempt,
                    None,
                    Some("cancelled during request".into()),
                ));
                break;
            };
            match send_result {
                Err(_) => {
                    terminal = Some(receipt(
                        &page.url,
                        FetchOutcome::TimedOut,
                        attempt,
                        None,
                        None,
                    ));
                    break;
                }
                Ok(Err(error)) => {
                    let outcome = if error.is_timeout() {
                        FetchOutcome::TimedOut
                    } else {
                        FetchOutcome::NetworkError
                    };
                    if attempt < limits.max_attempts {
                        if !retry_delay(attempt, None, limits, state.began).await {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                if limits.cancellation.is_cancelled() {
                                    FetchOutcome::Cancelled
                                } else {
                                    outcome
                                },
                                attempt,
                                None,
                                Some(if limits.cancellation.is_cancelled() {
                                    "cancelled during retry delay".into()
                                } else {
                                    "retry delay exceeded remaining run budget".into()
                                }),
                            ));
                            break;
                        }
                        continue;
                    }
                    terminal = Some(receipt(
                        &page.url,
                        outcome,
                        attempt,
                        None,
                        Some(error.to_string()),
                    ));
                    break;
                }
                Ok(Ok(response)) => {
                    let status = response.status();
                    if status == StatusCode::NOT_MODIFIED {
                        let loaded = if cached_before.is_none() || !sent_conditional_headers {
                            Err(anyhow::anyhow!(
                                "received 304 Not Modified without a valid conditional request"
                            ))
                        } else {
                            match cache {
                                Some(cache) => match cache.load(&cache_key) {
                                    Ok(Some(rep)) => Ok(rep),
                                    Ok(None) => Err(anyhow::anyhow!(
                                        "received 304 Not Modified without a cached representation"
                                    )),
                                    Err(err) => Err(anyhow::anyhow!(
                                        "received 304 Not Modified with invalid or untrusted cache entry: {err}"
                                    )),
                                },
                                None => Err(anyhow::anyhow!(
                                    "received 304 Not Modified without a configured conditional cache"
                                )),
                            }
                        };
                        let cached = match loaded {
                            Ok(rep) => rep,
                            Err(err) => {
                                partial = true;
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::HttpError,
                                    attempt,
                                    Some(status),
                                    Some(err.to_string()),
                                ));
                                break;
                            }
                        };

                        let final_url = response.url().to_string();
                        let updated_etag =
                            extract_safe_header(response.headers(), reqwest::header::ETAG)
                                .or(cached.etag);
                        let updated_last_modified =
                            extract_safe_header(response.headers(), reqwest::header::LAST_MODIFIED)
                                .or(cached.last_modified);
                        let updated_content_type =
                            extract_safe_header(response.headers(), reqwest::header::CONTENT_TYPE)
                                .or(cached.content_type);
                        let retrieved_at = now_rfc3339()?;

                        // Preserve prior_verified_at verbatim; never promote retrieved_at.
                        let refreshed = CachedRepresentation::new(
                            &cache_key,
                            updated_etag,
                            updated_last_modified,
                            updated_content_type,
                            cached.body,
                            retrieved_at.clone(),
                            cached.prior_verified_at,
                        );
                        if refreshed.body.len() > limits.max_response_bytes {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::BodyTooLarge,
                                attempt,
                                Some(status),
                                Some("cached 304 representation exceeds max_response_bytes".into()),
                            ));
                            break;
                        }
                        if let Some(cache) = cache
                            && let Err(err) = cache.store(&cache_key, &refreshed)
                        {
                            warnings.push(format!(
                                "failed to refresh conditional cache metadata for {}: {err}",
                                parsed
                            ));
                        }

                        let source_response = SourceResponse {
                            source,
                            requested_url: &page.url,
                            final_url: &final_url,
                            status_code: status.as_u16(),
                            content_type: refreshed.content_type.as_deref(),
                            body: &refreshed.body,
                            retrieved_at: &retrieved_at,
                            from_conditional_cache: true,
                        };
                        let remaining = limits.run_timeout.saturating_sub(state.began.elapsed());
                        let extract_result = tokio::select! {
                            _ = limits.cancellation.cancelled() => None,
                            result = tokio::time::timeout(remaining, adapter.extract(&source_response)) => Some(result),
                        };
                        let Some(extract_result) = extract_result else {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::Cancelled,
                                attempt,
                                Some(status),
                                Some("cancelled during extraction".into()),
                            ));
                            break;
                        };
                        match extract_result {
                            Err(_) => {
                                partial = true;
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::TimedOut,
                                    attempt,
                                    Some(status),
                                    Some("extraction exceeded run budget".into()),
                                ));
                            }
                            Ok(Ok(output)) => {
                                observations.extend(output.observations);
                                warnings.extend(output.warnings);
                                coverage_claims.push(output.coverage_claim);
                                enqueue_follow_urls(
                                    source,
                                    &parsed,
                                    output.follow_urls,
                                    page.depth,
                                    &start_origin,
                                    &start_scheme,
                                    &allowed_hosts,
                                    limits,
                                    &visited,
                                    &mut enqueued_urls,
                                    &mut queue,
                                    &mut fetches,
                                    &mut warnings,
                                    &mut follow_urls_enqueued,
                                    &mut partial,
                                    &mut blocked,
                                );
                                let mut r = receipt(
                                    &page.url,
                                    FetchOutcome::NotModifiedCached,
                                    attempt,
                                    Some(status),
                                    None,
                                );
                                r.final_url = Some(final_url);
                                r.bytes = refreshed.body.len();
                                terminal = Some(r);
                            }
                            Ok(Err(error)) => {
                                partial = true;
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::ParseError,
                                    attempt,
                                    Some(status),
                                    Some(error.to_string()),
                                ));
                            }
                        }
                        break;
                    }

                    if is_redirect_status(status) {
                        if !source.allow_redirects_within_allowed_hosts {
                            blocked = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::RedirectBlocked,
                                attempt,
                                Some(status),
                                Some("redirects disabled by source policy".into()),
                            ));
                            break;
                        }
                        let location = response
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|v| v.to_str().ok());
                        let target = location.and_then(|v| parsed.join(v).ok());
                        let valid_target = target.as_ref().and_then(|t| {
                            let scheme_ok = matches!(t.scheme(), "https" | "http")
                                && !(parsed.scheme() == "https" && t.scheme() == "http");
                            let userinfo_ok = t.username().is_empty() && t.password().is_none();
                            let host = normalized_url_host(t)?;
                            if scheme_ok && userinfo_ok && allowed_hosts.contains(&host) {
                                let mut clean = t.clone();
                                clean.set_fragment(None);
                                Some(clean)
                            } else {
                                None
                            }
                        });
                        if let Some(target) = valid_target {
                            if page.depth >= limits.max_depth {
                                partial = true;
                                fetches.push(receipt(
                                    target.as_str(),
                                    FetchOutcome::NotRun,
                                    0,
                                    None,
                                    Some("redirect target omitted at depth limit".into()),
                                ));
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::RedirectBlocked,
                                    attempt,
                                    Some(status),
                                    Some("redirect depth limit".into()),
                                ));
                                break;
                            }
                            if visited.contains(target.as_str())
                                || enqueued_urls.contains(target.as_str())
                            {
                                partial = true;
                                terminal = Some(receipt(
                                    &page.url,
                                    FetchOutcome::RedirectBlocked,
                                    attempt,
                                    Some(status),
                                    Some("redirect loop detected".into()),
                                ));
                                break;
                            }
                            enqueued_urls.insert(target.to_string());
                            queue.push_back(Page {
                                url: target.to_string(),
                                depth: page.depth + 1,
                            });
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::RedirectFollowed,
                                attempt,
                                Some(status),
                                None,
                            ));
                            break;
                        }
                        blocked = true;
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::RedirectBlocked,
                            attempt,
                            Some(status),
                            Some("redirect target outside allowed_hosts or unsafe scheme".into()),
                        ));
                        break;
                    }

                    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                        let retry_after = response
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok())
                            .and_then(parse_retry_after);
                        let mut r = receipt(
                            &page.url,
                            FetchOutcome::HttpError,
                            attempt,
                            Some(status),
                            None,
                        );
                        r.retry_after_seconds = retry_after;
                        if let Some(seconds) = retry_after {
                            let delay = Duration::from_secs(seconds);
                            state.origin_limiter.extend_cooldown(
                                &origin,
                                tokio::time::Instant::now(),
                                delay,
                            );
                        }
                        if attempt >= limits.max_attempts {
                            terminal = Some(r);
                            break;
                        }
                        if !retry_delay(attempt, retry_after, limits, state.began).await {
                            partial = true;
                            if limits.cancellation.is_cancelled() {
                                r.outcome = FetchOutcome::Cancelled;
                                r.message = Some("cancelled during retry delay".into());
                            } else {
                                r.message = Some("Retry-After exceeds remaining run budget".into());
                            }
                            terminal = Some(r);
                            break;
                        }
                        continue;
                    }

                    if !status.is_success() {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::HttpError,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }

                    if response
                        .content_length()
                        .is_some_and(|n| n as usize > limits.max_response_bytes)
                    {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::BodyTooLarge,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }

                    let final_url = response.url().to_string();
                    let etag = extract_safe_header(response.headers(), reqwest::header::ETAG);
                    let last_modified =
                        extract_safe_header(response.headers(), reqwest::header::LAST_MODIFIED);
                    let content_type =
                        extract_safe_header(response.headers(), reqwest::header::CONTENT_TYPE);
                    let mut response = response;
                    let mut bytes = Vec::new();
                    let mut too_large = false;
                    let mut body_error = None;
                    let mut body_timed_out = false;
                    let mut body_cancelled = false;
                    loop {
                        let remaining = limits.run_timeout.saturating_sub(state.began.elapsed());
                        let chunk_result = tokio::select! {
                            _ = limits.cancellation.cancelled() => None,
                            result = tokio::time::timeout(remaining, response.chunk()) => Some(result),
                        };
                        let Some(chunk_result) = chunk_result else {
                            body_cancelled = true;
                            break;
                        };
                        match chunk_result {
                            Err(_) => {
                                body_timed_out = true;
                                break;
                            }
                            Ok(Ok(Some(chunk)))
                                if bytes.len() + chunk.len() <= limits.max_response_bytes =>
                            {
                                bytes.extend_from_slice(&chunk)
                            }
                            Ok(Ok(Some(_))) => {
                                too_large = true;
                                break;
                            }
                            Ok(Ok(None)) => break,
                            Ok(Err(error)) => {
                                body_error = Some(error.to_string());
                                break;
                            }
                        }
                    }
                    if body_cancelled {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::Cancelled,
                            attempt,
                            Some(status),
                            Some("cancelled while reading response".into()),
                        ));
                        break;
                    }
                    if body_timed_out {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::TimedOut,
                            attempt,
                            Some(status),
                            Some("body read exceeded run budget".into()),
                        ));
                        break;
                    }
                    if let Some(error) = body_error {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::NetworkError,
                            attempt,
                            Some(status),
                            Some(error),
                        ));
                        break;
                    }
                    if too_large {
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::BodyTooLarge,
                            attempt,
                            Some(status),
                            None,
                        ));
                        break;
                    }

                    let body = String::from_utf8_lossy(&bytes).into_owned();
                    let retrieved_at = now_rfc3339()?;

                    if let Some(cache) = cache {
                        if etag.is_some() || last_modified.is_some() {
                            let prior_verified_at = cached_before
                                .as_ref()
                                .and_then(|c| c.prior_verified_at.clone());
                            let rep = CachedRepresentation::new(
                                &cache_key,
                                etag,
                                last_modified,
                                content_type.clone(),
                                body.clone(),
                                retrieved_at.clone(),
                                prior_verified_at,
                            );
                            if let Err(err) = cache.store(&cache_key, &rep) {
                                warnings.push(format!(
                                    "skipped conditional cache write for {}: {err}",
                                    parsed
                                ));
                            }
                        } else if cached_before.is_some() {
                            let _ = cache.remove(&cache_key);
                        }
                    }

                    let source_response = SourceResponse {
                        source,
                        requested_url: &page.url,
                        final_url: &final_url,
                        status_code: status.as_u16(),
                        content_type: content_type.as_deref(),
                        body: &body,
                        retrieved_at: &retrieved_at,
                        from_conditional_cache: false,
                    };
                    let remaining = limits.run_timeout.saturating_sub(state.began.elapsed());
                    let extract_result = tokio::select! {
                        _ = limits.cancellation.cancelled() => None,
                        result = tokio::time::timeout(remaining, adapter.extract(&source_response)) => Some(result),
                    };
                    let Some(extract_result) = extract_result else {
                        partial = true;
                        terminal = Some(receipt(
                            &page.url,
                            FetchOutcome::Cancelled,
                            attempt,
                            Some(status),
                            Some("cancelled during extraction".into()),
                        ));
                        break;
                    };
                    match extract_result {
                        Err(_) => {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::TimedOut,
                                attempt,
                                Some(status),
                                Some("extraction exceeded run budget".into()),
                            ));
                        }
                        Ok(Ok(output)) => {
                            observations.extend(output.observations);
                            warnings.extend(output.warnings);
                            coverage_claims.push(output.coverage_claim);
                            enqueue_follow_urls(
                                source,
                                &parsed,
                                output.follow_urls,
                                page.depth,
                                &start_origin,
                                &start_scheme,
                                &allowed_hosts,
                                limits,
                                &visited,
                                &mut enqueued_urls,
                                &mut queue,
                                &mut fetches,
                                &mut warnings,
                                &mut follow_urls_enqueued,
                                &mut partial,
                                &mut blocked,
                            );
                            let mut r = receipt(
                                &page.url,
                                FetchOutcome::Fetched,
                                attempt,
                                Some(status),
                                None,
                            );
                            r.final_url = Some(final_url);
                            r.bytes = bytes.len();
                            terminal = Some(r);
                        }
                        Ok(Err(error)) => {
                            partial = true;
                            terminal = Some(receipt(
                                &page.url,
                                FetchOutcome::ParseError,
                                attempt,
                                Some(status),
                                Some(error.to_string()),
                            ));
                        }
                    }
                    break;
                }
            }
        }
        if let Some(r) = terminal {
            if !matches!(
                r.outcome,
                FetchOutcome::Fetched
                    | FetchOutcome::NotModifiedCached
                    | FetchOutcome::RedirectFollowed
            ) {
                partial = true;
            }
            fetches.push(r);
        }
    }

    let any_success = fetches.iter().any(|f| {
        matches!(
            f.outcome,
            FetchOutcome::Fetched | FetchOutcome::NotModifiedCached
        )
    });
    let all_not_run = !fetches.is_empty()
        && fetches
            .iter()
            .all(|f| matches!(f.outcome, FetchOutcome::NotRun | FetchOutcome::Cancelled));

    let outcome = if !any_success && all_not_run {
        SourceOutcome::NotRun
    } else if blocked && !any_success {
        SourceOutcome::Blocked
    } else if !any_success {
        SourceOutcome::Failed
    } else if partial {
        SourceOutcome::Partial
    } else if fetches.is_empty() {
        SourceOutcome::Failed
    } else if observations.is_empty() {
        SourceOutcome::NoDiscovery
    } else {
        SourceOutcome::Complete
    };

    let coverage_claim = combine_coverage_claims(&coverage_claims, any_success, partial);
    let primary_error = if matches!(
        outcome,
        SourceOutcome::Complete | SourceOutcome::NoDiscovery
    ) {
        None
    } else {
        fetches.iter().find_map(|f| {
            if matches!(
                f.outcome,
                FetchOutcome::Fetched
                    | FetchOutcome::NotModifiedCached
                    | FetchOutcome::RedirectFollowed
            ) {
                None
            } else {
                f.message
                    .clone()
                    .or_else(|| Some(format!("fetch ended with {:?}", f.outcome)))
            }
        })
    };

    Ok((
        build_source_receipt(
            source,
            outcome,
            coverage_claim,
            source_retrieved_at,
            fetches,
            observations.len(),
            warnings,
            primary_error,
        ),
        observations,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_source_receipt(
    source: &SourceDescriptor,
    outcome: SourceOutcome,
    coverage_claim: SourceCoverageClaim,
    retrieved_at: String,
    fetches: Vec<FetchReceipt>,
    discovered_models: usize,
    warnings: Vec<String>,
    error: Option<String>,
) -> SourceRunReceipt {
    SourceRunReceipt {
        source_id: source.source_id.clone(),
        provider_id: source.provider_id.clone(),
        source_url: source.url.clone(),
        source_kind: source.kind,
        parser_id: source.parser_id.clone(),
        parser_version: source.parser_version.clone(),
        outcome,
        coverage_claim,
        retrieved_at,
        fetches,
        discovered_models,
        warnings,
        error,
    }
}

fn now_rfc3339() -> Result<String> {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|err| anyhow::anyhow!("failed to format UTC timestamp: {err}"))
}

fn normalized_url_host(url: &Url) -> Option<String> {
    let raw = url.host_str()?;
    let trimmed = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn effective_allowed_hosts(configured: &[String], start_host: &str) -> HashSet<String> {
    let mut set: HashSet<String> = configured
        .iter()
        .map(|h| {
            h.trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim_end_matches('.')
                .to_ascii_lowercase()
        })
        .filter(|h| !h.is_empty())
        .collect();
    if set.is_empty() {
        set.insert(start_host.to_string());
    }
    set
}

fn is_sensitive_auth_header(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "proxy-cookie"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "x-api-token"
    )
}

fn extract_safe_header(
    headers: &reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    let value = headers.get(name)?.to_str().ok()?.trim();
    if value.is_empty() || value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return None;
    }
    Some(value.to_string())
}

fn combine_coverage_claims(
    claims: &[SourceCoverageClaim],
    any_success: bool,
    partial: bool,
) -> SourceCoverageClaim {
    if !any_success || claims.is_empty() {
        return SourceCoverageClaim::Unverified;
    }
    if claims.contains(&SourceCoverageClaim::Unverified) {
        return SourceCoverageClaim::Unverified;
    }
    if claims.contains(&SourceCoverageClaim::CandidateDiscoveryOnly) {
        return SourceCoverageClaim::CandidateDiscoveryOnly;
    }
    if !partial
        && claims
            .iter()
            .all(|c| *c == SourceCoverageClaim::EnumeratedListedModelsOnly)
    {
        SourceCoverageClaim::EnumeratedListedModelsOnly
    } else {
        SourceCoverageClaim::PartialOrSubset
    }
}

#[allow(clippy::too_many_arguments)]
fn enqueue_follow_urls(
    source: &SourceDescriptor,
    base_url: &Url,
    follow_urls: Vec<String>,
    page_depth: usize,
    start_origin: &(String, u16),
    start_scheme: &str,
    allowed_hosts: &HashSet<String>,
    limits: &CrawlLimits,
    visited: &HashSet<String>,
    enqueued_urls: &mut HashSet<String>,
    queue: &mut VecDeque<Page>,
    fetches: &mut Vec<FetchReceipt>,
    warnings: &mut Vec<String>,
    follow_urls_enqueued: &mut usize,
    partial: &mut bool,
    blocked: &mut bool,
) {
    if follow_urls.is_empty() {
        return;
    }

    match &source.follow_policy {
        FollowLinkPolicy::None => {
            *partial = true;
            warnings.push(format!(
                "ignored {} follow URL(s) under FollowLinkPolicy::None",
                follow_urls.len()
            ));
            for url in follow_urls {
                fetches.push(receipt(
                    &url,
                    FetchOutcome::NotRun,
                    0,
                    None,
                    Some("follow URL disallowed by FollowLinkPolicy::None".into()),
                ));
            }
        }
        FollowLinkPolicy::SameOriginPathPrefix {
            prefixes,
            max_depth,
            max_follow_urls,
        } => {
            for raw_url in follow_urls {
                let Ok(mut target) = base_url.join(&raw_url) else {
                    *partial = true;
                    fetches.push(receipt(
                        &raw_url,
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("invalid follow URL".into()),
                    ));
                    continue;
                };
                if !target.username().is_empty() || target.password().is_some() {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        &raw_url,
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("follow URL must not embed credentials".into()),
                    ));
                    continue;
                }
                target.set_fragment(None);
                let Some(host) = normalized_url_host(&target) else {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("follow URL has no host".into()),
                    ));
                    continue;
                };
                let Some(port) = target.port_or_known_default() else {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("follow URL has no known port".into()),
                    ));
                    continue;
                };
                let base_origin =
                    normalized_url_host(base_url).zip(base_url.port_or_known_default());
                let origin_matches = (host.clone(), port) == *start_origin
                    || base_origin
                        .as_ref()
                        .is_some_and(|bo| *bo == (host.clone(), port));
                if target.scheme() != start_scheme
                    || !origin_matches
                    || !allowed_hosts.contains(&host)
                {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("follow URL outside same-origin policy".into()),
                    ));
                    continue;
                }
                if !prefixes.iter().any(|p| target.path().starts_with(p)) {
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::NotRun,
                        0,
                        None,
                        Some("follow URL path outside allowed prefixes".into()),
                    ));
                    continue;
                }
                if page_depth >= *max_depth || page_depth >= limits.max_depth {
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::NotRun,
                        0,
                        None,
                        Some("follow URL omitted at depth limit".into()),
                    ));
                    continue;
                }
                if *follow_urls_enqueued >= *max_follow_urls {
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::NotRun,
                        0,
                        None,
                        Some("follow URL omitted at max_follow_urls limit".into()),
                    ));
                    continue;
                }
                let target_str = target.to_string();
                if visited.contains(&target_str) || enqueued_urls.contains(&target_str) {
                    continue;
                }
                enqueued_urls.insert(target_str.clone());
                *follow_urls_enqueued += 1;
                queue.push_back(Page {
                    url: target_str,
                    depth: page_depth + 1,
                });
            }
        }
        FollowLinkPolicy::PaginationNextLink { max_pages } => {
            for raw_url in follow_urls {
                let Ok(mut target) = base_url.join(&raw_url) else {
                    *partial = true;
                    fetches.push(receipt(
                        &raw_url,
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("invalid pagination follow URL".into()),
                    ));
                    continue;
                };
                if !target.username().is_empty() || target.password().is_some() {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        &raw_url,
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("pagination URL must not embed credentials".into()),
                    ));
                    continue;
                }
                target.set_fragment(None);
                let scheme_ok = matches!(target.scheme(), "https" | "http")
                    && !(base_url.scheme() == "https" && target.scheme() == "http");
                let Some(host) = normalized_url_host(&target) else {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("pagination URL has no host".into()),
                    ));
                    continue;
                };
                if !scheme_ok || !allowed_hosts.contains(&host) {
                    *blocked = true;
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::HostBlocked,
                        0,
                        None,
                        Some("pagination URL outside allowed_hosts or unsafe scheme".into()),
                    ));
                    continue;
                }
                if page_depth >= limits.max_depth {
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::NotRun,
                        0,
                        None,
                        Some("pagination URL omitted at depth limit".into()),
                    ));
                    continue;
                }
                if enqueued_urls.len() >= *max_pages {
                    *partial = true;
                    fetches.push(receipt(
                        target.as_str(),
                        FetchOutcome::NotRun,
                        0,
                        None,
                        Some("pagination URL omitted at source max_pages limit".into()),
                    ));
                    continue;
                }
                let target_str = target.to_string();
                if visited.contains(&target_str) || enqueued_urls.contains(&target_str) {
                    continue;
                }
                enqueued_urls.insert(target_str.clone());
                queue.push_back(Page {
                    url: target_str,
                    depth: page_depth + 1,
                });
            }
        }
    }
}

enum PinnedClientError {
    PrivateAddress,
    Network(String),
    TimedOut,
    Cancelled,
}

async fn ensure_pinned_client(
    resolved_clients: &mut HashMap<(String, u16), reqwest::Client>,
    origin: &(String, u16),
    limits: &CrawlLimits,
    began: tokio::time::Instant,
) -> std::result::Result<reqwest::Client, PinnedClientError> {
    if let Some(client) = resolved_clients.get(origin) {
        return Ok(client.clone());
    }

    let (host, port) = origin;
    let mut addresses: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, *port)]
    } else {
        let lookup = tokio::net::lookup_host((host.as_str(), *port));
        let remaining = limits.run_timeout.saturating_sub(began.elapsed());
        let lookup = tokio::select! {
            _ = limits.cancellation.cancelled() => None,
            result = tokio::time::timeout(remaining, lookup) => Some(result),
        };
        match lookup {
            Some(Ok(Ok(addresses))) => addresses.collect(),
            Some(Ok(Err(error))) => {
                return Err(PinnedClientError::Network(format!(
                    "DNS lookup failed: {error}"
                )));
            }
            Some(Err(_)) => return Err(PinnedClientError::TimedOut),
            None => return Err(PinnedClientError::Cancelled),
        }
    };

    addresses.sort();
    addresses.dedup();

    if addresses.is_empty() || addresses.iter().any(|address| is_private(address.ip())) {
        #[cfg(not(test))]
        return Err(PinnedClientError::PrivateAddress);
        #[cfg(test)]
        if !limits.allow_private_hosts {
            return Err(PinnedClientError::PrivateAddress);
        }
    }

    let client = reqwest::Client::builder()
        .user_agent("almanac-scraper/0.1")
        .timeout(limits.request_timeout)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|err| PinnedClientError::Network(format!("HTTP client build failed: {err}")))?;

    resolved_clients.insert(origin.clone(), client.clone());
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spider::SpiderOutput;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FixtureSpider {
        url: String,
    }

    struct MultiUrlSpider {
        urls: Vec<String>,
        follow: Option<String>,
    }

    impl Spider for FixtureSpider {
        fn name(&self) -> &str {
            "fixture"
        }
        fn start_urls(&self) -> Vec<String> {
            vec![self.url.clone()]
        }
        async fn scrape(&self, _response: &HtmlResponse<'_>) -> Result<SpiderOutput> {
            Ok(SpiderOutput::new())
        }
    }

    impl Spider for MultiUrlSpider {
        fn name(&self) -> &str {
            "multi-fixture"
        }
        fn start_urls(&self) -> Vec<String> {
            self.urls.clone()
        }
        async fn scrape(&self, _response: &HtmlResponse<'_>) -> Result<SpiderOutput> {
            let mut output = SpiderOutput::new();
            if let Some(url) = &self.follow {
                output.follow_urls.push(url.clone());
            }
            Ok(output)
        }
    }

    #[test]
    fn rejects_non_public_addresses() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "::1",
            "fc00::1",
            "fe80::1",
        ] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn retries_rate_limit_and_reports_final_receipt_without_provider_network() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let server_calls = calls.clone();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 1024];
                let _ = stream.read(&mut request).await;
                let n = server_calls.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                } else {
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                        )
                        .await
                        .unwrap();
                }
            }
        });
        let limits = CrawlLimits {
            allow_private_hosts: true,
            min_retry_delay: Duration::ZERO,
            ..CrawlLimits::default()
        };
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: format!("http://{addr}/"),
            },
            limits,
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(receipt.fetches[0].attempts, 2);
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::Fetched);
    }

    #[tokio::test]
    async fn interrupted_chunked_body_is_not_parsed_as_success() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\nGOOD\r\n5\r\npart")
                .await
                .unwrap();
        });
        let limits = CrawlLimits {
            allow_private_hosts: true,
            ..CrawlLimits::default()
        };
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: format!("http://{addr}/"),
            },
            limits,
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(receipt.status, RunStatus::Failed);
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::NetworkError);
        assert!(receipt.models.is_empty());
    }

    #[tokio::test]
    async fn redirect_loop_is_reported_in_receipt() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    format!("HTTP/1.1 302 Found\r\nLocation: http://{addr}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes(),
                )
                .await
                .unwrap();
        });
        let limits = CrawlLimits {
            allow_private_hosts: true,
            ..CrawlLimits::default()
        };
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: format!("http://{addr}/"),
            },
            limits,
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(receipt.status, RunStatus::Failed);
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::RedirectBlocked);
        assert_eq!(
            receipt.fetches[0].message.as_deref(),
            Some("redirect loop detected")
        );
    }

    #[tokio::test]
    async fn followed_redirect_is_not_terminal_success_when_target_fails() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 1024];
                let _ = stream.read(&mut request).await;
                let response = if index == 0 {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{addr}/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .into()
                };
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: format!("http://{addr}/start"),
            },
            CrawlLimits {
                allow_private_hosts: true,
                min_retry_delay: Duration::ZERO,
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(receipt.status, RunStatus::Failed);
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::RedirectFollowed);
        assert_eq!(receipt.fetches[0].status_code, Some(302));
        assert_eq!(receipt.fetches[1].outcome, FetchOutcome::HttpError);
        assert_eq!(receipt.fetches[1].status_code, Some(404));
    }

    #[tokio::test]
    async fn retry_after_over_budget_is_not_retried_early() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let server_calls = calls.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            server_calls.fetch_add(1, Ordering::SeqCst);
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 60\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });
        let limits = CrawlLimits {
            allow_private_hosts: true,
            max_retry_delay: Duration::from_secs(5),
            ..CrawlLimits::default()
        };
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: format!("http://{addr}/"),
            },
            limits,
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(receipt.status, RunStatus::Failed);
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::HttpError);
        assert_eq!(receipt.fetches[0].retry_after_seconds, Some(60));
    }

    #[tokio::test]
    async fn retry_after_cools_down_subsequent_same_origin_urls() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 1024];
                let _ = stream.read(&mut request).await.unwrap();
                let response = if index == 0 {
                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                };
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let began = tokio::time::Instant::now();
        let receipt = run_spider_receipt(
            MultiUrlSpider {
                urls: vec![
                    format!("http://{addr}/first"),
                    format!("http://{addr}/second"),
                ],
                follow: None,
            },
            CrawlLimits {
                allow_private_hosts: true,
                min_retry_delay: Duration::ZERO,
                max_attempts: 1,
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert!(began.elapsed() >= Duration::from_secs(1));
        assert_eq!(receipt.fetches.len(), 2);
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::HttpError);
        assert_eq!(receipt.fetches[1].outcome, FetchOutcome::Fetched);
    }

    #[tokio::test]
    async fn retry_after_over_remaining_budget_records_queued_url() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 60\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        });
        let second = format!("http://{addr}/second");
        let receipt = run_spider_receipt(
            MultiUrlSpider {
                urls: vec![format!("http://{addr}/first"), second.clone()],
                follow: None,
            },
            CrawlLimits {
                allow_private_hosts: true,
                run_timeout: Duration::from_millis(300),
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(receipt.fetches.len(), 2);
        assert_eq!(receipt.fetches[0].retry_after_seconds, Some(60));
        assert_eq!(receipt.fetches[1].requested_url, second);
        assert_eq!(receipt.fetches[1].outcome, FetchOutcome::NotRun);
    }

    #[tokio::test]
    async fn follow_url_omitted_at_depth_cap_has_receipt() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });
        let target = format!("http://{addr}/omitted");
        let receipt = run_spider_receipt(
            MultiUrlSpider {
                urls: vec![format!("http://{addr}/start")],
                follow: Some(target.clone()),
            },
            CrawlLimits {
                allow_private_hosts: true,
                max_depth: 0,
                min_retry_delay: Duration::ZERO,
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert!(receipt.fetches.iter().any(|f| {
            f.requested_url == target
                && f.outcome == FetchOutcome::NotRun
                && f.message
                    .as_deref()
                    .is_some_and(|m| m.contains("depth limit"))
        }));
        assert_eq!(receipt.status, RunStatus::Partial);
    }

    #[tokio::test]
    async fn cancellation_is_recorded_without_starting_a_request() {
        let token = CancellationToken::new();
        token.cancel();
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: "http://192.0.2.1/models".into(),
            },
            CrawlLimits {
                cancellation: token,
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::Cancelled);
    }

    #[tokio::test]
    async fn cancellation_interrupts_retry_delay() {
        let token = CancellationToken::new();
        let cancel = token.clone();
        let limits = CrawlLimits {
            min_retry_delay: Duration::from_secs(30),
            cancellation: token,
            ..CrawlLimits::default()
        };
        let began = tokio::time::Instant::now();
        let task = tokio::spawn(async move { retry_delay(1, None, &limits, began).await });
        tokio::task::yield_now().await;
        cancel.cancel();
        assert!(!task.await.unwrap());
    }

    #[tokio::test]
    async fn exhausted_request_budget_has_a_receipt() {
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: "http://192.0.2.1/models".into(),
            },
            CrawlLimits {
                max_requests: 0,
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::NotRun);
        assert!(
            receipt.fetches[0]
                .message
                .as_deref()
                .unwrap()
                .contains("budget")
        );
    }

    #[tokio::test]
    async fn exhausted_time_budget_has_a_receipt_without_dns() {
        let receipt = run_spider_receipt(
            FixtureSpider {
                url: "http://192.0.2.1/models".into(),
            },
            CrawlLimits {
                run_timeout: Duration::ZERO,
                ..CrawlLimits::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(receipt.fetches[0].outcome, FetchOutcome::NotRun);
        assert!(
            receipt.fetches[0]
                .message
                .as_deref()
                .unwrap()
                .contains("budget")
        );
    }

    #[test]
    fn parses_retry_after_seconds_and_http_date() {
        assert_eq!(parse_retry_after("17"), Some(17));
        assert!(parse_retry_after("Wed, 21 Oct 2037 07:28:00 GMT").unwrap() > 0);
    }
}

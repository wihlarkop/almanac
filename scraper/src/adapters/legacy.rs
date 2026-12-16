use crate::observation::ModelObservationBundle;
use crate::sources::{
    FieldCapability, FollowLinkPolicy, ProviderSourceAdapter, SourceAuthority, SourceCoverageClaim,
    SourceCoverageExpectation, SourceDescriptor, SourceDisposition, SourceExtractionOutput,
    SourceKind, SourceResponse,
};
use crate::spider::{HtmlResponse, Spider};
use anyhow::Result;
use reqwest::Url;
use std::collections::HashSet;
use std::fmt;

/// Parser version recorded on observations produced by `LegacySpiderAdapter`.
pub const LEGACY_PARSER_VERSION: &str = "legacy-1";
/// Maximum crawl depth enforced on legacy multi-page follow links.
pub const LEGACY_FOLLOW_MAX_DEPTH: usize = 3;
/// Maximum follow URLs enforced on legacy multi-page follow links.
pub const LEGACY_FOLLOW_MAX_URLS: usize = 20;

/// Adapts any existing `Spider` implementation to the typed
/// `ProviderSourceAdapter` contract while preserving candidate-only,
/// unverified legacy provenance and fail-closed pricing semantics.
pub struct LegacySpiderAdapter<S: Spider> {
    adapter_id: String,
    provider_id: String,
    spider: S,
}

impl<S: Spider> LegacySpiderAdapter<S> {
    /// Wrap a legacy `Spider`, deriving `provider_id` from `spider.name()`.
    pub fn new(spider: S) -> Self {
        let provider_id = spider.name().to_string();
        Self::with_provider_id(provider_id, spider)
    }

    /// Wrap a legacy `Spider` under an explicit canonical `provider_id`.
    pub fn with_provider_id(provider_id: impl Into<String>, spider: S) -> Self {
        let provider_id = provider_id.into();
        let adapter_id = format!("legacy:{provider_id}");
        Self {
            adapter_id,
            provider_id,
            spider,
        }
    }

    /// Borrow the underlying legacy spider.
    pub fn spider(&self) -> &S {
        &self.spider
    }

    /// Unwrap the underlying legacy spider.
    pub fn into_inner(self) -> S {
        self.spider
    }
}

impl<S: Spider> fmt::Debug for LegacySpiderAdapter<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LegacySpiderAdapter")
            .field("adapter_id", &self.adapter_id)
            .field("provider_id", &self.provider_id)
            .finish()
    }
}

impl<S: Spider> ProviderSourceAdapter for LegacySpiderAdapter<S> {
    fn adapter_id(&self) -> &str {
        &self.adapter_id
    }

    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        let start_urls = self.spider.start_urls();
        let request_headers = self.spider.headers();

        let mut seen_hosts = HashSet::new();
        let mut allowed_hosts = Vec::new();
        let mut seen_prefixes = HashSet::new();
        let mut origin_prefixes = Vec::new();

        for raw_url in &start_urls {
            if let Ok(parsed) = Url::parse(raw_url)
                && matches!(parsed.scheme(), "https" | "http")
                && let Some(host) = parsed.host_str()
            {
                let host_lower = host.to_ascii_lowercase();
                if seen_hosts.insert(host_lower.clone()) {
                    allowed_hosts.push(host_lower);
                }
                let origin_prefix = format!("{}/", parsed.origin().ascii_serialization());
                if seen_prefixes.insert(origin_prefix.clone()) {
                    origin_prefixes.push(origin_prefix);
                }
            }
        }

        let follow_policy = FollowLinkPolicy::SameOriginPathPrefix {
            prefixes: origin_prefixes,
            max_depth: LEGACY_FOLLOW_MAX_DEPTH,
            max_follow_urls: LEGACY_FOLLOW_MAX_URLS,
        };

        start_urls
            .into_iter()
            .enumerate()
            .map(|(idx, url)| {
                let disposition = match Url::parse(&url) {
                    Ok(parsed)
                        if matches!(parsed.scheme(), "https" | "http")
                            && parsed.host_str().is_some() =>
                    {
                        SourceDisposition::Active
                    }
                    _ => SourceDisposition::Unsupported {
                        reason: format!("invalid or unsupported legacy start URL: {url}"),
                    },
                };

                SourceDescriptor {
                    source_id: format!("legacy:{}:{idx}", self.provider_id),
                    provider_id: self.provider_id.clone(),
                    url,
                    kind: SourceKind::LegacySpider,
                    declared_capabilities: vec![
                        FieldCapability::ModelId,
                        FieldCapability::DisplayName,
                        FieldCapability::ContextWindow,
                        FieldCapability::MaxOutputTokens,
                        FieldCapability::Pricing,
                    ],
                    authority: SourceAuthority::Unverified,
                    parser_id: self.adapter_id.clone(),
                    parser_version: LEGACY_PARSER_VERSION.to_string(),
                    allowed_hosts: allowed_hosts.clone(),
                    allow_redirects_within_allowed_hosts: true,
                    coverage_expectation: SourceCoverageExpectation::DiscoveryCandidateOnly,
                    follow_policy: follow_policy.clone(),
                    disposition,
                    request_headers: request_headers.clone(),
                }
            })
            .collect()
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        if !response.is_success_status() {
            anyhow::bail!(
                "legacy spider '{}' cannot extract from non-success HTTP status {}",
                self.provider_id,
                response.status_code
            );
        }

        let spider_output = self
            .spider
            .scrape(&HtmlResponse {
                url: response.final_url,
                body: response.body,
            })
            .await?;

        let observations = spider_output
            .items
            .iter()
            .map(|item| {
                ModelObservationBundle::from_legacy_scraped_model(
                    item,
                    &response.source.source_id,
                    response.retrieved_at,
                    &response.source.parser_id,
                    &response.source.parser_version,
                )
            })
            .collect();

        let mut extraction =
            SourceExtractionOutput::new(SourceCoverageClaim::CandidateDiscoveryOnly);
        extraction.observations = observations;
        extraction.follow_urls = spider_output.follow_urls;
        Ok(extraction)
    }
}

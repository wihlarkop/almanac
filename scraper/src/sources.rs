use crate::engine::FetchReceipt;
use crate::observation::ModelObservationBundle;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::future::Future;
use std::str::FromStr;

/// Classification of an official or legacy discovery source for a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    PublicModelListApi,
    OfficialOpenApiJson,
    OfficialChangelog,
    OfficialReleaseFeedRss,
    Sitemap,
    StructuredDocs,
    StaticHtml,
    JsonLdEmbedded,
    LegacySpider,
}

impl SourceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PublicModelListApi => "public_model_list_api",
            Self::OfficialOpenApiJson => "official_open_api_json",
            Self::OfficialChangelog => "official_changelog",
            Self::OfficialReleaseFeedRss => "official_release_feed_rss",
            Self::Sitemap => "sitemap",
            Self::StructuredDocs => "structured_docs",
            Self::StaticHtml => "static_html",
            Self::JsonLdEmbedded => "json_ld_embedded",
            Self::LegacySpider => "legacy_spider",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Authorship authority of a source, explicitly separating official source
/// identity from confirmed first-party model authorship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceAuthority {
    FirstPartyCreator,
    MixedCreatorHostPlatform,
    ThirdPartyHostExcluded,
    Unverified,
}

impl SourceAuthority {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FirstPartyCreator => "first_party_creator",
            Self::MixedCreatorHostPlatform => "mixed_creator_host_platform",
            Self::ThirdPartyHostExcluded => "third_party_host_excluded",
            Self::Unverified => "unverified",
        }
    }

    pub const fn is_first_party_creator(self) -> bool {
        matches!(self, Self::FirstPartyCreator)
    }
}

impl fmt::Display for SourceAuthority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Catalog field families that a source descriptor declares it may yield.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldCapability {
    ModelId,
    DisplayName,
    ModelFamily,
    Alias,
    Replacement,
    ContextWindow,
    MaxOutputTokens,
    LifecycleStatus,
    ReleaseDate,
    DeprecationDate,
    SunsetDate,
    Modalities,
    Capabilities,
    Parameters,
    EndpointFamily,
    SupportedEndpointFamilies,
    DecisionApi,
    Pricing,
}

impl FieldCapability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelId => "model_id",
            Self::DisplayName => "display_name",
            Self::ModelFamily => "model_family",
            Self::Alias => "alias",
            Self::Replacement => "replacement",
            Self::ContextWindow => "context_window",
            Self::MaxOutputTokens => "max_output_tokens",
            Self::LifecycleStatus => "lifecycle_status",
            Self::ReleaseDate => "release_date",
            Self::DeprecationDate => "deprecation_date",
            Self::SunsetDate => "sunset_date",
            Self::Modalities => "modalities",
            Self::Capabilities => "capabilities",
            Self::Parameters => "parameters",
            Self::EndpointFamily => "endpoint_family",
            Self::SupportedEndpointFamilies => "supported_endpoint_families",
            Self::DecisionApi => "decision_api",
            Self::Pricing => "pricing",
        }
    }
}

impl fmt::Display for FieldCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FieldCapability {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "model_id" => Ok(Self::ModelId),
            "display_name" => Ok(Self::DisplayName),
            "model_family" => Ok(Self::ModelFamily),
            "alias" => Ok(Self::Alias),
            "replacement" => Ok(Self::Replacement),
            "context_window" => Ok(Self::ContextWindow),
            "max_output_tokens" => Ok(Self::MaxOutputTokens),
            "lifecycle_status" => Ok(Self::LifecycleStatus),
            "release_date" => Ok(Self::ReleaseDate),
            "deprecation_date" => Ok(Self::DeprecationDate),
            "sunset_date" => Ok(Self::SunsetDate),
            "modalities" => Ok(Self::Modalities),
            "capabilities" => Ok(Self::Capabilities),
            "parameters" => Ok(Self::Parameters),
            "endpoint_family" => Ok(Self::EndpointFamily),
            "supported_endpoint_families" => Ok(Self::SupportedEndpointFamilies),
            "decision_api" => Ok(Self::DecisionApi),
            "pricing" => Ok(Self::Pricing),
            _ => anyhow::bail!("unknown field capability: {s}"),
        }
    }
}

/// Intended coverage role of a source before extraction runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceCoverageExpectation {
    AuthoritativeModelIndex,
    PartialModelSubset,
    PricingOnly,
    LifecycleChangelog,
    DetailCard,
    DiscoveryCandidateOnly,
}

impl SourceCoverageExpectation {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthoritativeModelIndex => "authoritative_model_index",
            Self::PartialModelSubset => "partial_model_subset",
            Self::PricingOnly => "pricing_only",
            Self::LifecycleChangelog => "lifecycle_changelog",
            Self::DetailCard => "detail_card",
            Self::DiscoveryCandidateOnly => "discovery_candidate_only",
        }
    }
}

impl fmt::Display for SourceCoverageExpectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Bounded link-following policy for multi-page source adapters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowLinkPolicy {
    None,
    SameOriginPathPrefix {
        prefixes: Vec<String>,
        max_depth: usize,
        max_follow_urls: usize,
    },
    PaginationNextLink {
        max_pages: usize,
    },
}

/// Operational disposition controlling whether a source may be fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceDisposition {
    Active,
    Unsupported { reason: String },
    BlockedByPolicy { reason: String },
}

impl SourceDisposition {
    pub const fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }
}

/// Typed descriptor for a single provider source endpoint or document.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceDescriptor {
    pub source_id: String,
    pub provider_id: String,
    pub url: String,
    pub kind: SourceKind,
    pub declared_capabilities: Vec<FieldCapability>,
    pub authority: SourceAuthority,
    pub parser_id: String,
    pub parser_version: String,
    pub allowed_hosts: Vec<String>,
    pub allow_redirects_within_allowed_hosts: bool,
    pub coverage_expectation: SourceCoverageExpectation,
    pub follow_policy: FollowLinkPolicy,
    pub disposition: SourceDisposition,
    /// Optional request headers (e.g., public API bearer tokens).
    /// Never serialized into receipts or printed in debug logs.
    #[serde(default, skip_serializing)]
    pub request_headers: Vec<(String, String)>,
}

impl SourceDescriptor {
    pub const fn is_active(&self) -> bool {
        self.disposition.is_active()
    }
}

impl fmt::Debug for SourceDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_headers: Vec<(&str, &str)> = self
            .request_headers
            .iter()
            .map(|(name, _)| (name.as_str(), "<redacted>"))
            .collect();
        f.debug_struct("SourceDescriptor")
            .field("source_id", &self.source_id)
            .field("provider_id", &self.provider_id)
            .field("url", &self.url)
            .field("kind", &self.kind)
            .field("declared_capabilities", &self.declared_capabilities)
            .field("authority", &self.authority)
            .field("parser_id", &self.parser_id)
            .field("parser_version", &self.parser_version)
            .field("allowed_hosts", &self.allowed_hosts)
            .field(
                "allow_redirects_within_allowed_hosts",
                &self.allow_redirects_within_allowed_hosts,
            )
            .field("coverage_expectation", &self.coverage_expectation)
            .field("follow_policy", &self.follow_policy)
            .field("disposition", &self.disposition)
            .field("request_headers", &redacted_headers)
            .finish()
    }
}

/// Transport/execution outcome for a source run, distinct from coverage claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOutcome {
    Complete,
    Partial,
    Failed,
    Blocked,
    NoDiscovery,
    Unsupported,
    NotRun,
    Unverified,
}

impl SourceOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
            Self::NoDiscovery => "no_discovery",
            Self::Unsupported => "unsupported",
            Self::NotRun => "not_run",
            Self::Unverified => "unverified",
        }
    }
}

impl fmt::Display for SourceOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit claim about what a source extraction proved about catalog coverage.
/// Intentionally omits any automatic authoritative-full-catalog promotion from
/// HTTP 200 or nonempty output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceCoverageClaim {
    Unverified,
    CandidateDiscoveryOnly,
    EnumeratedListedModelsOnly,
    PartialOrSubset,
}

impl SourceCoverageClaim {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::CandidateDiscoveryOnly => "candidate_discovery_only",
            Self::EnumeratedListedModelsOnly => "enumerated_listed_models_only",
            Self::PartialOrSubset => "partial_or_subset",
        }
    }
}

impl fmt::Display for SourceCoverageClaim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Borrowed HTTP/cache response passed to a `ProviderSourceAdapter` for extraction.
#[derive(Debug, Clone, Copy)]
pub struct SourceResponse<'a> {
    pub source: &'a SourceDescriptor,
    pub requested_url: &'a str,
    pub final_url: &'a str,
    pub status_code: u16,
    pub content_type: Option<&'a str>,
    pub body: &'a str,
    pub retrieved_at: &'a str,
    pub from_conditional_cache: bool,
}

impl<'a> SourceResponse<'a> {
    pub const fn is_success_status(&self) -> bool {
        self.status_code >= 200 && self.status_code < 300
    }

    pub const fn is_extractable(&self) -> bool {
        self.is_success_status() || (self.status_code == 304 && self.from_conditional_cache)
    }
}

/// Structured output returned by extracting one fetched source response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceExtractionOutput {
    pub observations: Vec<ModelObservationBundle>,
    pub follow_urls: Vec<String>,
    pub unsupported_fields: Vec<(FieldCapability, String)>,
    pub warnings: Vec<String>,
    pub coverage_claim: SourceCoverageClaim,
}

impl SourceExtractionOutput {
    pub fn new(coverage_claim: SourceCoverageClaim) -> Self {
        Self {
            observations: Vec::new(),
            follow_urls: Vec::new(),
            unsupported_fields: Vec::new(),
            warnings: Vec::new(),
            coverage_claim,
        }
    }

    pub fn with_warning(mut self, warning: impl Into<String>) -> Self {
        self.warnings.push(warning.into());
        self
    }

    pub fn with_unsupported_field(
        mut self,
        capability: FieldCapability,
        reason: impl Into<String>,
    ) -> Self {
        self.unsupported_fields.push((capability, reason.into()));
        self
    }
}

impl Default for SourceExtractionOutput {
    fn default() -> Self {
        Self::new(SourceCoverageClaim::Unverified)
    }
}

/// Multi-source extraction contract implemented by provider adapters.
pub trait ProviderSourceAdapter: Send + Sync {
    fn adapter_id(&self) -> &str;
    fn provider_id(&self) -> &str;
    fn sources(&self) -> Vec<SourceDescriptor>;
    fn extract(
        &self,
        response: &SourceResponse<'_>,
    ) -> impl Future<Output = anyhow::Result<SourceExtractionOutput>> + Send;
}

/// Execution receipt for a single source descriptor within a provider run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceRunReceipt {
    pub source_id: String,
    pub provider_id: String,
    pub source_url: String,
    pub source_kind: SourceKind,
    pub parser_id: String,
    pub parser_version: String,
    pub outcome: SourceOutcome,
    pub coverage_claim: SourceCoverageClaim,
    pub retrieved_at: String,
    pub fetches: Vec<FetchReceipt>,
    pub discovered_models: usize,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

/// Aggregated receipt across all sources evaluated for one provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderMultiSourceReceipt {
    pub provider_id: String,
    pub overall_outcome: SourceOutcome,
    pub sources: Vec<SourceRunReceipt>,
    pub observations_count: usize,
}

impl ProviderMultiSourceReceipt {
    pub fn from_sources(
        provider_id: impl Into<String>,
        sources: Vec<SourceRunReceipt>,
        observations_count: usize,
    ) -> Self {
        let overall_outcome = aggregate_source_outcomes(&sources);
        Self {
            provider_id: provider_id.into(),
            overall_outcome,
            sources,
            observations_count,
        }
    }
}

/// Conservatively aggregates per-source outcomes without promoting partial or
/// mixed results into `SourceOutcome::Complete`.
pub fn aggregate_source_outcomes(sources: &[SourceRunReceipt]) -> SourceOutcome {
    if sources.is_empty() {
        return SourceOutcome::NotRun;
    }

    let first = sources[0].outcome;
    if sources.iter().all(|s| s.outcome == first) {
        return first;
    }

    let any_complete_or_partial = sources
        .iter()
        .any(|s| matches!(s.outcome, SourceOutcome::Complete | SourceOutcome::Partial));
    let any_no_discovery = sources
        .iter()
        .any(|s| s.outcome == SourceOutcome::NoDiscovery);
    let any_blocked = sources.iter().any(|s| s.outcome == SourceOutcome::Blocked);
    let any_failed = sources.iter().any(|s| s.outcome == SourceOutcome::Failed);

    if any_complete_or_partial || any_no_discovery {
        SourceOutcome::Partial
    } else if any_blocked && !any_failed {
        SourceOutcome::Blocked
    } else if any_failed {
        SourceOutcome::Failed
    } else {
        SourceOutcome::Unverified
    }
}

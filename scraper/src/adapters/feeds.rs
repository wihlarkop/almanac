use crate::observation::{
    Confidence, FieldState, ModelObservationBundle, ObservedField, ObservedLifecycle, bound_excerpt,
};
use crate::sources::{
    FieldCapability, FollowLinkPolicy, ProviderSourceAdapter, SourceAuthority, SourceCoverageClaim,
    SourceCoverageExpectation, SourceDescriptor, SourceDisposition, SourceExtractionOutput,
    SourceKind, SourceResponse,
};
use crate::spiders::doc_page::looks_like_model_id;
use anyhow::{Result, bail};
use reqwest::Url;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const PARSER_ID: &str = "changelog_feed_adapter";
pub const PARSER_VERSION: &str = "0.1.0";

pub const MAX_XML_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_XML_DEPTH: usize = 32;
pub const MAX_XML_ELEMENTS: usize = 50_000;
pub const MAX_ATTRS_PER_TAG: usize = 32;
pub const MAX_ELEMENT_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_URL_BYTES: usize = 2048;
pub const MAX_CHANGELOG_BYTES: usize = 4 * 1024 * 1024;

const CHANGELOG_CODE_NOISE: &[&str] = &[
    "model_id",
    "output_format",
    "sample_rate",
    "bit_rate",
    "voice_id",
    "api_key",
    "base_url",
    "content_type",
    "max_tokens",
    "max_completion_tokens",
    "stop_sequences",
    "response_format",
    "audio_format",
    "input_text",
    "system_prompt",
    "user_agent",
    "api-changes",
    "api_changes",
    "release-notes",
    "release_notes",
    "rate_limit",
    "retry_after",
    "en-us",
    "en-gb",
    "utf-8",
    "iso-8601",
    "yyyy-mm-dd",
    "application-json",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedExtractConfig {
    pub max_entries: usize,
    pub max_follow_urls: usize,
    pub max_candidates_per_entry: usize,
    pub allowed_follow_prefixes: Vec<String>,
    pub model_id_prefixes: Vec<String>,
    pub extract_heuristic_ids: bool,
}

impl Default for FeedExtractConfig {
    fn default() -> Self {
        Self {
            max_entries: 100,
            max_follow_urls: 25,
            max_candidates_per_entry: 16,
            allowed_follow_prefixes: Vec::new(),
            model_id_prefixes: Vec::new(),
            extract_heuristic_ids: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChangelogExtractConfig {
    pub max_sections: usize,
    pub max_follow_urls: usize,
    pub max_candidates_per_section: usize,
    pub allowed_follow_prefixes: Vec<String>,
    pub model_id_prefixes: Vec<String>,
    pub extract_heuristic_ids: bool,
}

impl Default for ChangelogExtractConfig {
    fn default() -> Self {
        Self {
            max_sections: 100,
            max_follow_urls: 25,
            max_candidates_per_section: 16,
            allowed_follow_prefixes: Vec::new(),
            model_id_prefixes: Vec::new(),
            extract_heuristic_ids: true,
        }
    }
}

/// Parses XML `<urlset>/<url>/<loc>` and `<sitemapindex>/<sitemap>/<loc>` with
/// bounded size, nesting, entity safety, same-host/prefix filtering, and
/// `SourceCoverageClaim::CandidateDiscoveryOnly`.
pub fn extract_sitemap_urls(
    response: &SourceResponse<'_>,
    allowed_prefixes: &[String],
    max_urls: usize,
) -> Result<SourceExtractionOutput> {
    ensure_extractable_response(response)?;
    let base_url = parse_response_base_url(response)?;

    let mut cursor = XmlCursor::new(response.body)?;
    let mut stack: Vec<String> = Vec::new();
    let mut root_kind: Option<SitemapRoot> = None;
    let mut in_entry = false;
    let mut in_loc = false;
    let mut loc_buf = String::new();

    let mut seen = HashSet::new();
    let mut output = SourceExtractionOutput::new(SourceCoverageClaim::CandidateDiscoveryOnly)
        .with_unsupported_field(
            FieldCapability::ModelId,
            "sitemap only discovers candidate URLs; fetch target pages for model extraction",
        );

    let mut total_locs_seen = 0usize;
    let mut filtered_out = 0usize;
    let mut truncated = false;

    while let Some(ev) = cursor.next_event()? {
        match ev {
            XmlEvent::Start {
                local_name,
                self_closing,
                ..
            } => {
                let lower = local_name.to_ascii_lowercase();
                if root_kind.is_none() {
                    root_kind = match lower.as_str() {
                        "urlset" => Some(SitemapRoot::Urlset),
                        "sitemapindex" => Some(SitemapRoot::Sitemapindex),
                        _ => bail!(
                            "expected <urlset> or <sitemapindex> root element, found <{local_name}>"
                        ),
                    };
                }

                if !self_closing {
                    stack.push(lower.clone());
                    if stack.len() > MAX_XML_DEPTH {
                        bail!("XML nesting depth exceeds maximum ({MAX_XML_DEPTH})");
                    }
                    let expected_entry = match root_kind {
                        Some(SitemapRoot::Urlset) => "url",
                        Some(SitemapRoot::Sitemapindex) => "sitemap",
                        None => "",
                    };
                    if stack.len() == 2 && lower == expected_entry {
                        in_entry = true;
                    } else if stack.len() == 3 && in_entry && lower == "loc" {
                        in_loc = true;
                        loc_buf.clear();
                    }
                }
            }
            XmlEvent::Text(text) => {
                if in_loc {
                    append_bounded(&mut loc_buf, &text, MAX_URL_BYTES);
                }
            }
            XmlEvent::End { local_name } => {
                let lower = local_name.to_ascii_lowercase();
                if in_loc && lower == "loc" {
                    in_loc = false;
                    let raw_loc = loc_buf.trim();
                    if !raw_loc.is_empty() {
                        total_locs_seen += 1;
                        if max_urls == 0 || output.follow_urls.len() >= max_urls {
                            truncated = true;
                            break;
                        }
                        match normalize_and_filter_url(
                            raw_loc,
                            &base_url,
                            &response.source.allowed_hosts,
                            allowed_prefixes,
                        ) {
                            Some(valid_url) => {
                                if seen.insert(valid_url.clone()) {
                                    output.follow_urls.push(valid_url);
                                }
                            }
                            None => {
                                filtered_out += 1;
                            }
                        }
                    }
                    loc_buf.clear();
                } else if stack.len() == 2 && in_entry {
                    in_entry = false;
                }
                pop_tag(&mut stack, &lower);
            }
        }
    }

    if truncated {
        output.warnings.push(format!(
            "sitemap URL extraction stopped at max_urls cap ({max_urls})"
        ));
    }
    if filtered_out > 0 {
        output.warnings.push(format!(
            "filtered {filtered_out} sitemap URL(s) outside allowed host/prefix policy"
        ));
    }
    if total_locs_seen == 0 {
        output
            .warnings
            .push("sitemap contained no <loc> entries".to_string());
    }

    Ok(output)
}

/// Parses RSS `<item>` and Atom `<entry>` feeds with bounded item/URL limits,
/// extracting candidate model IDs and explicit keyword-matched release or
/// deprecation signals without inferring retirement from absence.
pub fn extract_rss_atom_feed(
    response: &SourceResponse<'_>,
    config: &FeedExtractConfig,
) -> Result<SourceExtractionOutput> {
    ensure_extractable_response(response)?;
    let base_url = parse_response_base_url(response)?;

    let mut cursor = XmlCursor::new(response.body)?;
    let mut stack: Vec<String> = Vec::new();
    let mut feed_format: Option<FeedFormat> = None;

    let mut active_entry: Option<RawFeedEntry> = None;
    let mut entry_depth: usize = 0;
    let mut active_field: Option<FeedField> = None;
    let mut field_depth: usize = 0;
    let mut field_buf = String::new();
    let mut inline_code_buf: Option<(usize, String)> = None;

    let mut entries: Vec<RawFeedEntry> = Vec::new();
    let mut truncated_entries = false;

    while let Some(ev) = cursor.next_event()? {
        match ev {
            XmlEvent::Start {
                local_name,
                attrs,
                self_closing,
            } => {
                let lower = local_name.to_ascii_lowercase();
                if feed_format.is_none() {
                    feed_format = match lower.as_str() {
                        "rss" | "rdf" => Some(FeedFormat::Rss),
                        "feed" => Some(FeedFormat::Atom),
                        _ => bail!(
                            "expected RSS (<rss>/<rdf:RDF>) or Atom (<feed>) root element, found <{local_name}>"
                        ),
                    };
                }

                let next_depth = stack.len() + 1;
                if next_depth > MAX_XML_DEPTH {
                    bail!("XML nesting depth exceeds maximum ({MAX_XML_DEPTH})");
                }

                let is_entry_tag = match feed_format {
                    Some(FeedFormat::Rss) => lower == "item",
                    Some(FeedFormat::Atom) => lower == "entry",
                    None => false,
                };

                if active_entry.is_none() && is_entry_tag && !self_closing {
                    if entries.len() >= config.max_entries {
                        truncated_entries = true;
                        break;
                    }
                    active_entry = Some(RawFeedEntry::default());
                    entry_depth = next_depth;
                } else if let Some(entry) = active_entry.as_mut() {
                    if active_field.is_none() && next_depth == entry_depth + 1 {
                        if lower == "link" {
                            if let Some(href) = select_atom_link_href(&attrs) {
                                entry.atom_links.push(href);
                            }
                            if !self_closing {
                                active_field = Some(FeedField::Link);
                                field_depth = next_depth;
                                field_buf.clear();
                            }
                        } else if let Some(kind) = classify_feed_field(&lower)
                            && !self_closing
                        {
                            active_field = Some(kind);
                            field_depth = next_depth;
                            field_buf.clear();
                        }
                    } else if active_field.is_some() {
                        // Preserve inline HTML/XHTML links and code tags inside <content>/<description>.
                        if lower == "a"
                            && let Some(href) = find_attr(&attrs, "href")
                        {
                            entry.inline_links.push(href.to_string());
                        }
                        if matches!(lower.as_str(), "code" | "pre")
                            && !self_closing
                            && inline_code_buf.is_none()
                        {
                            inline_code_buf = Some((next_depth, String::new()));
                        }
                        if matches!(
                            lower.as_str(),
                            "p" | "div" | "li" | "br" | "h1" | "h2" | "h3" | "h4"
                        ) {
                            append_bounded(&mut field_buf, "\n", MAX_ELEMENT_TEXT_BYTES);
                        }
                    }
                }

                if !self_closing {
                    stack.push(lower);
                }
            }
            XmlEvent::Text(text) => {
                if active_field.is_some() {
                    append_bounded(&mut field_buf, &text, MAX_ELEMENT_TEXT_BYTES);
                    if let Some((_, code_buf)) = inline_code_buf.as_mut() {
                        append_bounded(code_buf, &text, MAX_ELEMENT_TEXT_BYTES);
                    }
                }
            }
            XmlEvent::End { local_name } => {
                let lower = local_name.to_ascii_lowercase();
                let matching_depth = stack.iter().rposition(|t| t == &lower).map(|pos| pos + 1);

                if let (Some(depth), Some((code_depth, code_text))) =
                    (matching_depth, inline_code_buf.as_ref())
                    && depth == *code_depth
                    && matches!(lower.as_str(), "code" | "pre")
                {
                    if let Some(entry) = active_entry.as_mut() {
                        entry.inline_code_fragments.push(code_text.clone());
                    }
                    inline_code_buf = None;
                }

                if let (Some(depth), Some(field)) = (matching_depth, active_field)
                    && depth == field_depth
                {
                    if let Some(entry) = active_entry.as_mut() {
                        let val = field_buf.trim().to_string();
                        if !val.is_empty() {
                            match field {
                                FeedField::Title => entry.title = Some(val),
                                FeedField::Link => entry.rss_links.push(val),
                                FeedField::Published => {
                                    if entry.published.is_none() {
                                        entry.published = Some(val);
                                    }
                                }
                                FeedField::Updated => {
                                    if entry.updated.is_none() {
                                        entry.updated = Some(val);
                                    }
                                }
                                FeedField::Body => entry.body_fragments.push(val),
                            }
                        }
                    }
                    active_field = None;
                    field_buf.clear();
                } else if active_entry.is_some()
                    && matching_depth.is_some_and(|depth| depth == entry_depth)
                {
                    if let Some(entry) = active_entry.take() {
                        entries.push(entry);
                    }
                    active_field = None;
                    inline_code_buf = None;
                    field_buf.clear();
                }

                pop_tag(&mut stack, &lower);
            }
        }
    }

    if let Some(entry) = active_entry.take()
        && entries.len() < config.max_entries
    {
        entries.push(entry);
    }

    let mut sections = Vec::with_capacity(entries.len());
    for entry in entries {
        sections.push(feed_entry_to_section(entry));
    }

    let mut output = analyze_sections(
        response,
        &base_url,
        sections,
        SectionAnalyzePolicy {
            max_follow_urls: config.max_follow_urls,
            max_candidates_per_section: config.max_candidates_per_entry,
            allowed_follow_prefixes: &config.allowed_follow_prefixes,
            model_id_prefixes: &config.model_id_prefixes,
            extract_heuristic_ids: config.extract_heuristic_ids,
        },
        "feed entry",
    );

    if truncated_entries {
        output.warnings.push(format!(
            "feed entry extraction stopped at max_entries cap ({})",
            config.max_entries
        ));
    }

    Ok(output)
}

/// Parses HTML or Markdown changelog sections (`<article>`, `<section>`,
/// `h2`/`h3`, `<time>`, `<code>`) for release/deprecation/sunset signals and
/// bounded follow links without ever inferring retirement from absence.
pub fn extract_changelog_entries(
    response: &SourceResponse<'_>,
    config: &ChangelogExtractConfig,
) -> Result<SourceExtractionOutput> {
    ensure_extractable_response(response)?;
    if response.body.len() > MAX_CHANGELOG_BYTES {
        bail!(
            "changelog body ({} bytes) exceeds maximum allowed ({MAX_CHANGELOG_BYTES} bytes)",
            response.body.len()
        );
    }
    let base_url = parse_response_base_url(response)?;

    let (sections, truncated) = if is_markdown_changelog(response.content_type, response.body) {
        parse_markdown_changelog(response.body, config.max_sections)
    } else {
        parse_html_changelog(response.body, config.max_sections)
    };

    let mut output = analyze_sections(
        response,
        &base_url,
        sections,
        SectionAnalyzePolicy {
            max_follow_urls: config.max_follow_urls,
            max_candidates_per_section: config.max_candidates_per_section,
            allowed_follow_prefixes: &config.allowed_follow_prefixes,
            model_id_prefixes: &config.model_id_prefixes,
            extract_heuristic_ids: config.extract_heuristic_ids,
        },
        "changelog section",
    );

    if truncated {
        output.warnings.push(format!(
            "changelog extraction stopped at max_sections cap ({})",
            config.max_sections
        ));
    }

    Ok(output)
}

/// Configurable `ProviderSourceAdapter` for providers with documented
/// changelogs, release RSS/Atom feeds, or sitemaps.
#[derive(Debug, Clone)]
pub struct ChangelogFeedAdapter {
    adapter_id: String,
    provider_id: String,
    sources: Vec<SourceDescriptor>,
    feed_config: FeedExtractConfig,
    changelog_config: ChangelogExtractConfig,
    sitemap_allowed_prefixes: Vec<String>,
    sitemap_max_urls: usize,
}

impl ChangelogFeedAdapter {
    /// Creates an adapter configured with an `OfficialChangelog` source.
    /// Defaults `authority` to `SourceAuthority::Unverified` unless promoted via
    /// `.with_authority(...)` or constructed from a curated preset such as `cartesia()`.
    pub fn new(provider_id: impl Into<String>, changelog_url: impl Into<String>) -> Result<Self> {
        let provider_id = provider_id.into();
        let url_str = changelog_url.into();
        let host = extract_validated_host(&url_str)?;

        let descriptor = SourceDescriptor {
            source_id: format!("{provider_id}-changelog"),
            provider_id: provider_id.clone(),
            url: url_str,
            kind: SourceKind::OfficialChangelog,
            declared_capabilities: changelog_declared_capabilities(),
            authority: SourceAuthority::Unverified,
            parser_id: PARSER_ID.to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec![host],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::LifecycleChangelog,
            follow_policy: FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: Vec::new(),
                max_depth: 1,
                max_follow_urls: 25,
            },
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        };

        Ok(Self {
            adapter_id: format!("{provider_id}-changelog-feed"),
            provider_id,
            sources: vec![descriptor],
            feed_config: FeedExtractConfig::default(),
            changelog_config: ChangelogExtractConfig::default(),
            sitemap_allowed_prefixes: Vec::new(),
            sitemap_max_urls: 50,
        })
    }

    /// Preset proof adapter for Cartesia's documented TTS API changes page.
    pub fn cartesia() -> Self {
        let mut adapter = Self::new(
            "cartesia",
            "https://docs.cartesia.ai/build-with-cartesia/tts-models/api-changes",
        )
        .expect("static Cartesia changelog URL is valid");
        adapter = adapter
            .with_authority(SourceAuthority::FirstPartyCreator)
            .with_model_id_prefixes(vec![
                "sonic-".to_string(),
                "sonic".to_string(),
                "ink-".to_string(),
            ])
            .with_allowed_follow_prefixes(vec!["/build-with-cartesia/".to_string()]);
        adapter
    }

    pub fn with_feed_url(mut self, feed_url: impl Into<String>) -> Result<Self> {
        let url_str = feed_url.into();
        let host = extract_validated_host(&url_str)?;
        let authority = self
            .sources
            .first()
            .map(|s| s.authority)
            .unwrap_or(SourceAuthority::Unverified);

        self.sources.push(SourceDescriptor {
            source_id: format!("{}-release-feed", self.provider_id),
            provider_id: self.provider_id.clone(),
            url: url_str,
            kind: SourceKind::OfficialReleaseFeedRss,
            declared_capabilities: changelog_declared_capabilities(),
            authority,
            parser_id: PARSER_ID.to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec![host],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::LifecycleChangelog,
            follow_policy: FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: self.feed_config.allowed_follow_prefixes.clone(),
                max_depth: 1,
                max_follow_urls: self.feed_config.max_follow_urls,
            },
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        });
        Ok(self)
    }

    pub fn with_sitemap_url(mut self, sitemap_url: impl Into<String>) -> Result<Self> {
        let url_str = sitemap_url.into();
        let host = extract_validated_host(&url_str)?;
        let authority = self
            .sources
            .first()
            .map(|s| s.authority)
            .unwrap_or(SourceAuthority::Unverified);

        self.sources.push(SourceDescriptor {
            source_id: format!("{}-sitemap", self.provider_id),
            provider_id: self.provider_id.clone(),
            url: url_str,
            kind: SourceKind::Sitemap,
            declared_capabilities: Vec::new(),
            authority,
            parser_id: PARSER_ID.to_string(),
            parser_version: PARSER_VERSION.to_string(),
            allowed_hosts: vec![host],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::DiscoveryCandidateOnly,
            follow_policy: FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: self.sitemap_allowed_prefixes.clone(),
                max_depth: 1,
                max_follow_urls: self.sitemap_max_urls,
            },
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        });
        Ok(self)
    }

    pub fn with_authority(mut self, authority: SourceAuthority) -> Self {
        for source in &mut self.sources {
            source.authority = authority;
        }
        self
    }

    pub fn with_model_id_prefixes(mut self, prefixes: Vec<String>) -> Self {
        self.feed_config.model_id_prefixes = prefixes.clone();
        self.changelog_config.model_id_prefixes = prefixes;
        self
    }

    pub fn with_allowed_follow_prefixes(mut self, prefixes: Vec<String>) -> Self {
        self.feed_config.allowed_follow_prefixes = prefixes.clone();
        self.changelog_config.allowed_follow_prefixes = prefixes.clone();
        self.sitemap_allowed_prefixes = prefixes.clone();
        for source in &mut self.sources {
            if let FollowLinkPolicy::SameOriginPathPrefix {
                prefixes: existing, ..
            } = &mut source.follow_policy
            {
                *existing = prefixes.clone();
            }
        }
        self
    }

    pub fn with_feed_config(mut self, config: FeedExtractConfig) -> Self {
        self.feed_config = config;
        self
    }

    pub fn with_changelog_config(mut self, config: ChangelogExtractConfig) -> Self {
        self.changelog_config = config;
        self
    }

    pub fn with_sitemap_limits(mut self, allowed_prefixes: Vec<String>, max_urls: usize) -> Self {
        self.sitemap_allowed_prefixes = allowed_prefixes.clone();
        self.sitemap_max_urls = max_urls;
        for source in &mut self.sources {
            if source.kind == SourceKind::Sitemap {
                let max_depth = match source.follow_policy {
                    FollowLinkPolicy::SameOriginPathPrefix { max_depth, .. } => max_depth,
                    _ => 1,
                };
                source.follow_policy = FollowLinkPolicy::SameOriginPathPrefix {
                    prefixes: allowed_prefixes.clone(),
                    max_depth,
                    max_follow_urls: max_urls,
                };
            }
        }
        self
    }

    pub fn with_sources(mut self, sources: Vec<SourceDescriptor>) -> Self {
        self.sources = sources;
        self
    }
}

impl ProviderSourceAdapter for ChangelogFeedAdapter {
    fn adapter_id(&self) -> &str {
        &self.adapter_id
    }

    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        self.sources.clone()
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        match response.source.kind {
            SourceKind::Sitemap => {
                let prefixes = if !self.sitemap_allowed_prefixes.is_empty() {
                    self.sitemap_allowed_prefixes.as_slice()
                } else if let FollowLinkPolicy::SameOriginPathPrefix { prefixes, .. } =
                    &response.source.follow_policy
                {
                    prefixes.as_slice()
                } else {
                    &[]
                };
                extract_sitemap_urls(response, prefixes, self.sitemap_max_urls)
            }
            SourceKind::OfficialReleaseFeedRss => {
                extract_rss_atom_feed(response, &self.feed_config)
            }
            SourceKind::OfficialChangelog | SourceKind::StructuredDocs | SourceKind::StaticHtml => {
                let mut out = extract_changelog_entries(response, &self.changelog_config)?;
                // Only enqueue follow URLs from the primary source URL so depth-1
                // crawls do not emit hundreds of depth-limit NotRun receipts.
                let eff = if response.final_url.is_empty() {
                    response.requested_url
                } else {
                    response.final_url
                };
                if eff.trim_end_matches('/') != response.source.url.trim_end_matches('/') {
                    out.follow_urls.clear();
                }
                Ok(out)
            }
            other => bail!("ChangelogFeedAdapter does not support source kind {other}"),
        }
    }
}

fn changelog_declared_capabilities() -> Vec<FieldCapability> {
    vec![
        FieldCapability::ModelId,
        FieldCapability::LifecycleStatus,
        FieldCapability::ReleaseDate,
        FieldCapability::DeprecationDate,
        FieldCapability::SunsetDate,
        FieldCapability::Replacement,
    ]
}

fn extract_validated_host(url_str: &str) -> Result<String> {
    let parsed = Url::parse(url_str)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("source URL must use http or https scheme: {url_str}");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("source URL must not embed credentials: {url_str}");
    }
    let Some(host) = parsed.host_str() else {
        bail!("source URL is missing a host: {url_str}");
    };
    Ok(host.to_ascii_lowercase())
}

// ── Shared response & URL helpers ─────────────────────────────────────────────

fn ensure_extractable_response(response: &SourceResponse<'_>) -> Result<()> {
    if !response.is_extractable() {
        bail!(
            "cannot extract source '{}' from HTTP status {}",
            response.source.source_id,
            response.status_code
        );
    }
    Ok(())
}

fn parse_response_base_url(response: &SourceResponse<'_>) -> Result<Url> {
    Url::parse(response.final_url)
        .or_else(|_| Url::parse(response.requested_url))
        .or_else(|_| Url::parse(&response.source.url))
        .map_err(|err| anyhow::anyhow!("invalid base URL on source response: {err}"))
}

fn normalize_and_filter_url(
    raw: &str,
    base_url: &Url,
    allowed_hosts: &[String],
    allowed_prefixes: &[String],
) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let mut parsed = match Url::parse(trimmed) {
        Ok(u) => u,
        Err(_) => base_url.join(trimmed).ok()?,
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }

    let base_host = base_url.host_str()?;
    let cand_host = parsed.host_str()?;
    if !cand_host.eq_ignore_ascii_case(base_host) {
        return None;
    }
    if !allowed_hosts.is_empty()
        && !allowed_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(cand_host))
    {
        return None;
    }
    if parsed.port_or_known_default() != base_url.port_or_known_default() {
        return None;
    }

    parsed.set_fragment(None);

    if !allowed_prefixes.is_empty() && !matches_allowed_prefix(&parsed, base_url, allowed_prefixes)
    {
        return None;
    }

    Some(parsed.to_string())
}

fn matches_allowed_prefix(candidate: &Url, base_url: &Url, allowed_prefixes: &[String]) -> bool {
    let cand_path = candidate.path();
    for prefix in allowed_prefixes {
        let p = prefix.trim();
        if p.is_empty() {
            continue;
        }
        if p.starts_with("http://") || p.starts_with("https://") {
            if let Ok(prefix_url) = Url::parse(p)
                && prefix_url
                    .host_str()
                    .is_some_and(|h| h.eq_ignore_ascii_case(base_url.host_str().unwrap_or("")))
                && cand_path.starts_with(prefix_url.path())
            {
                return true;
            }
        } else {
            let normalized = if p.starts_with('/') {
                p.to_string()
            } else {
                format!("/{p}")
            };
            if cand_path.starts_with(&normalized) {
                return true;
            }
        }
    }
    false
}

fn append_bounded(buf: &mut String, chunk: &str, max_bytes: usize) {
    if buf.len() >= max_bytes || chunk.is_empty() {
        return;
    }
    let remaining = max_bytes - buf.len();
    if chunk.len() <= remaining {
        buf.push_str(chunk);
        return;
    }
    let mut end = remaining;
    while end > 0 && !chunk.is_char_boundary(end) {
        end -= 1;
    }
    if end > 0 {
        buf.push_str(&chunk[..end]);
    }
}

// ── Bounded pure-Rust XML cursor ──────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SitemapRoot {
    Urlset,
    Sitemapindex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeedFormat {
    Rss,
    Atom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeedField {
    Title,
    Link,
    Published,
    Updated,
    Body,
}

#[derive(Debug, Default)]
struct RawFeedEntry {
    title: Option<String>,
    rss_links: Vec<String>,
    atom_links: Vec<String>,
    inline_links: Vec<String>,
    published: Option<String>,
    updated: Option<String>,
    body_fragments: Vec<String>,
    inline_code_fragments: Vec<String>,
}

enum XmlEvent {
    Start {
        local_name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End {
        local_name: String,
    },
    Text(String),
}

struct XmlCursor<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    elements_seen: usize,
}

impl<'a> XmlCursor<'a> {
    fn new(src: &'a str) -> Result<Self> {
        if src.len() > MAX_XML_BYTES {
            bail!(
                "XML document ({} bytes) exceeds maximum allowed ({MAX_XML_BYTES} bytes)",
                src.len()
            );
        }
        let trimmed = src.trim_start_matches('\u{feff}');
        Ok(Self {
            src: trimmed,
            bytes: trimmed.as_bytes(),
            pos: 0,
            elements_seen: 0,
        })
    }

    fn next_event(&mut self) -> Result<Option<XmlEvent>> {
        loop {
            if self.pos >= self.bytes.len() {
                return Ok(None);
            }
            if self.bytes[self.pos] != b'<' {
                let start = self.pos;
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'<' {
                    self.pos += 1;
                }
                let raw = &self.src[start..self.pos];
                if !raw.is_empty() {
                    return Ok(Some(XmlEvent::Text(decode_xml_entities(raw))));
                }
                continue;
            }

            let rest = &self.src[self.pos..];
            if let Some(after) = rest.strip_prefix("<!--") {
                let Some(end_rel) = after.find("-->") else {
                    bail!("unterminated XML comment");
                };
                self.pos += 4 + end_rel + 3;
                continue;
            }
            if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let Some(end_rel) = after.find("]]>") else {
                    bail!("unterminated XML CDATA section");
                };
                let data = &after[..end_rel];
                self.pos += 9 + end_rel + 3;
                return Ok(Some(XmlEvent::Text(data.to_string())));
            }
            if let Some(after) = rest.strip_prefix("<?") {
                let Some(end_rel) = after.find("?>") else {
                    bail!("unterminated XML processing instruction");
                };
                self.pos += 2 + end_rel + 2;
                continue;
            }
            if starts_with_ignore_ascii_case(rest, "<!entity") {
                bail!("XML <!ENTITY declarations are disallowed");
            }
            if starts_with_ignore_ascii_case(rest, "<!doctype") {
                let Some(gt_rel) = find_tag_end(&self.bytes[self.pos..]) else {
                    bail!("unterminated XML <!DOCTYPE declaration");
                };
                let decl = &self.src[self.pos..self.pos + gt_rel + 1];
                if decl.contains('[') || contains_ignore_ascii_case(decl, "<!entity") {
                    bail!("XML internal DTD subset / entity declarations are disallowed");
                }
                self.pos += gt_rel + 1;
                continue;
            }
            if rest.starts_with("<!") {
                let Some(gt_rel) = find_tag_end(&self.bytes[self.pos..]) else {
                    bail!("unterminated XML declaration");
                };
                self.pos += gt_rel + 1;
                continue;
            }

            let Some(gt_rel) = find_tag_end(&self.bytes[self.pos..]) else {
                bail!("unterminated XML tag");
            };
            let inside = self.src[self.pos + 1..self.pos + gt_rel].trim();
            self.pos += gt_rel + 1;

            if inside.is_empty() {
                continue;
            }

            self.elements_seen += 1;
            if self.elements_seen > MAX_XML_ELEMENTS {
                bail!("XML element count exceeds maximum ({MAX_XML_ELEMENTS})");
            }

            if let Some(end_name) = inside.strip_prefix('/') {
                let name = end_name.trim();
                let local_name = strip_xml_prefix(name).to_string();
                return Ok(Some(XmlEvent::End { local_name }));
            }

            let (tag_body, self_closing) = if let Some(stripped) = inside.strip_suffix('/') {
                (stripped.trim_end(), true)
            } else {
                (inside, false)
            };

            let (raw_name, attr_slice) = split_tag_name_and_attrs(tag_body);
            if raw_name.is_empty() {
                continue;
            }
            let local_name = strip_xml_prefix(raw_name).to_string();
            let attrs = parse_xml_attrs(attr_slice);
            return Ok(Some(XmlEvent::Start {
                local_name,
                attrs,
                self_closing,
            }));
        }
    }
}

fn find_tag_end(bytes: &[u8]) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, &b) in bytes.iter().enumerate().skip(1) {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(idx);
        }
    }
    None
}

fn split_tag_name_and_attrs(tag_body: &str) -> (&str, &str) {
    match tag_body.find(char::is_whitespace) {
        Some(idx) => (&tag_body[..idx], tag_body[idx..].trim_start()),
        None => (tag_body, ""),
    }
}

fn strip_xml_prefix(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn pop_tag(stack: &mut Vec<String>, closing_lower: &str) {
    if let Some(pos) = stack.iter().rposition(|t| t == closing_lower) {
        stack.truncate(pos);
    }
}

fn parse_xml_attrs(input: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() && attrs.len() < MAX_ATTRS_PER_TAG {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let raw_name = &input[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let slice = &input[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            decode_xml_entities(slice)
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            decode_xml_entities(&input[val_start..i])
        };

        let local = strip_xml_prefix(raw_name).to_ascii_lowercase();
        if !local.is_empty() {
            attrs.push((local, val));
        }
    }

    attrs
}

fn find_attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn select_atom_link_href(attrs: &[(String, String)]) -> Option<String> {
    let href = find_attr(attrs, "href")?.trim();
    if href.is_empty() {
        return None;
    }
    match find_attr(attrs, "rel").map(str::trim) {
        None | Some("") | Some("alternate") => Some(href.to_string()),
        Some(_) => None,
    }
}

fn classify_feed_field(local_lower: &str) -> Option<FeedField> {
    match local_lower {
        "title" => Some(FeedField::Title),
        "pubdate" | "published" | "date" => Some(FeedField::Published),
        "updated" => Some(FeedField::Updated),
        "description" | "summary" | "content" | "encoded" => Some(FeedField::Body),
        _ => None,
    }
}

fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        if bytes[i] != b'&' {
            let next = input[i..]
                .find('&')
                .map(|rel| i + rel)
                .unwrap_or(bytes.len());
            out.push_str(&input[i..next]);
            i = next;
            continue;
        }

        let search_end = (i + 16).min(bytes.len());
        let semi_rel = input[i + 1..search_end].find(';');
        let Some(rel) = semi_rel else {
            out.push('&');
            i += 1;
            continue;
        };

        let entity = &input[i + 1..i + 1 + rel];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(safe_xml_scalar)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(safe_xml_scalar)
            }
            _ => None,
        };

        if let Some(ch) = decoded {
            out.push(ch);
            i += 1 + rel + 1;
        } else {
            out.push('&');
            i += 1;
        }
    }

    out
}

fn safe_xml_scalar(code: u32) -> Option<char> {
    if code == 0 {
        return None;
    }
    let ch = char::from_u32(code)?;
    if ch.is_control() && !matches!(ch, '\t' | '\n' | '\r') {
        return None;
    }
    Some(ch)
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

// ── Section extraction (feed entries, HTML changelogs, Markdown changelogs) ───

#[derive(Debug, Default)]
struct ExtractedSection {
    heading: Option<String>,
    dates: Vec<String>,
    text_lines: Vec<String>,
    code_fragments: Vec<String>,
    links: Vec<String>,
}

fn feed_entry_to_section(entry: RawFeedEntry) -> ExtractedSection {
    let mut section = ExtractedSection {
        heading: entry.title.clone(),
        ..Default::default()
    };

    if let Some(title) = &entry.title {
        section.text_lines.push(title.clone());
        if let Some(date) = extract_iso_date(title) {
            section.dates.push(date);
        }
    }
    for raw_date in entry.published.into_iter().chain(entry.updated) {
        if let Some(iso) = extract_iso_date(&raw_date) {
            section.dates.push(iso);
        }
    }

    section.links.extend(entry.atom_links);
    section.links.extend(entry.rss_links);
    section.links.extend(entry.inline_links);
    section.code_fragments.extend(entry.inline_code_fragments);

    for fragment in entry.body_fragments {
        if fragment.contains('<') && fragment.contains('>') {
            let html = Html::parse_fragment(&fragment);
            if let Ok(code_sel) = Selector::parse("code, pre") {
                for el in html.select(&code_sel) {
                    let txt: String = el.text().collect();
                    if !txt.trim().is_empty() {
                        section.code_fragments.push(txt);
                    }
                }
            }
            if let Ok(a_sel) = Selector::parse("a[href]") {
                for el in html.select(&a_sel) {
                    if let Some(href) = el.value().attr("href") {
                        section.links.push(href.to_string());
                    }
                }
            }
            let plain: String = html.root_element().text().collect();
            for line in plain.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    section.text_lines.push(trimmed.to_string());
                }
            }
        } else {
            collect_markdown_backticks(&fragment, &mut section.code_fragments);
            for line in fragment.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    section.text_lines.push(trimmed.to_string());
                }
            }
        }
    }

    section
}

fn is_markdown_changelog(content_type: Option<&str>, body: &str) -> bool {
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("markdown") {
            return true;
        }
        if lower.contains("html") || lower.contains("xhtml") {
            return false;
        }
    }

    let has_html_markers = contains_ignore_ascii_case(body, "<html")
        || contains_ignore_ascii_case(body, "<body")
        || contains_ignore_ascii_case(body, "<article")
        || contains_ignore_ascii_case(body, "<section")
        || contains_ignore_ascii_case(body, "<h1")
        || contains_ignore_ascii_case(body, "<h2")
        || contains_ignore_ascii_case(body, "<h3")
        || contains_ignore_ascii_case(body, "<div")
        || contains_ignore_ascii_case(body, "<p>");

    if has_html_markers {
        return false;
    }

    body.lines().take(200).any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("## ") || trimmed.starts_with("### ") || trimmed.starts_with("# ")
    })
}

fn parse_markdown_changelog(body: &str, max_sections: usize) -> (Vec<ExtractedSection>, bool) {
    let mut sections: Vec<ExtractedSection> = Vec::new();
    let mut current: Option<ExtractedSection> = None;
    let mut in_fence = false;
    let mut truncated = false;

    for raw_line in body.lines().take(20_000) {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }

        if !in_fence && (trimmed.starts_with("## ") || trimmed.starts_with("### ")) {
            if let Some(done) = current.take()
                && !section_is_empty(&done)
            {
                if sections.len() >= max_sections {
                    truncated = true;
                    break;
                }
                sections.push(done);
            }
            if sections.len() >= max_sections {
                truncated = true;
                break;
            }
            let heading = trimmed.trim_start_matches('#').trim().to_string();
            let mut next = ExtractedSection {
                heading: Some(heading.clone()),
                ..Default::default()
            };
            if let Some(date) = extract_iso_date(&heading) {
                next.dates.push(date);
            }
            collect_markdown_backticks(&heading, &mut next.code_fragments);
            collect_markdown_links(&heading, &mut next.links);
            next.text_lines.push(heading);
            current = Some(next);
            continue;
        }

        if trimmed.is_empty() {
            continue;
        }

        let sec = current.get_or_insert_with(ExtractedSection::default);
        if in_fence {
            sec.code_fragments.push(trimmed.to_string());
        } else {
            collect_markdown_backticks(trimmed, &mut sec.code_fragments);
            collect_markdown_links(trimmed, &mut sec.links);
            if let Some(date) = extract_iso_date(trimmed) {
                sec.dates.push(date);
            }
            sec.text_lines.push(trimmed.to_string());
        }
    }

    if !truncated
        && let Some(done) = current.take()
        && !section_is_empty(&done)
    {
        if sections.len() >= max_sections {
            truncated = true;
        } else {
            sections.push(done);
        }
    }

    (sections, truncated)
}

fn collect_markdown_backticks(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        let snippet = after[..end].trim();
        if !snippet.is_empty() {
            out.push(snippet.to_string());
        }
        rest = &after[end + 1..];
    }
}

fn collect_markdown_links(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some(open) = rest.find("](") {
        let after = &rest[open + 2..];
        let Some(close) = after.find(')') else {
            break;
        };
        let href = after[..close]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim();
        if !href.is_empty() {
            out.push(href.to_string());
        }
        rest = &after[close + 1..];
    }
}

fn parse_html_changelog(body: &str, max_sections: usize) -> (Vec<ExtractedSection>, bool) {
    let doc = Html::parse_document(body);
    let article_sel = Selector::parse("article").expect("valid article selector");
    let section_sel = Selector::parse("section").expect("valid section selector");
    let heading_sel = Selector::parse("h2, h3").expect("valid heading selector");

    let mut leaf_containers: Vec<scraper::ElementRef<'_>> = doc
        .select(&article_sel)
        .filter(|el| el.select(&article_sel).next().is_none())
        .collect();

    if leaf_containers.is_empty() {
        leaf_containers = doc
            .select(&section_sel)
            .filter(|el| el.select(&section_sel).next().is_none())
            .collect();
    }

    let mut sections = Vec::new();
    let mut truncated = false;

    if !leaf_containers.is_empty() {
        for container in leaf_containers {
            if sections.len() >= max_sections {
                truncated = true;
                break;
            }
            let heading_count = container.select(&heading_sel).take(2).count();
            if heading_count > 1 {
                let remaining = max_sections - sections.len();
                let (split, hit_cap) = split_element_by_headings(container, remaining);
                sections.extend(split);
                if hit_cap {
                    truncated = true;
                    break;
                }
            } else {
                let sec = extract_single_html_container(container);
                if !section_is_empty(&sec) {
                    sections.push(sec);
                }
            }
        }
        return (sections, truncated);
    }

    let root = doc.root_element();
    split_element_by_headings(root, max_sections)
}

fn extract_single_html_container(container: scraper::ElementRef<'_>) -> ExtractedSection {
    let heading_sel = Selector::parse("h1, h2, h3, h4").expect("valid heading selector");
    let time_sel = Selector::parse("time").expect("valid time selector");
    let code_sel = Selector::parse("code, pre").expect("valid code selector");
    let a_sel = Selector::parse("a[href]").expect("valid link selector");
    let text_sel = Selector::parse("p, li, td, th, blockquote").expect("valid text selector");
    let p_sel = Selector::parse("p").expect("valid p selector");

    let mut sec = ExtractedSection::default();

    if let Some(h) = container.select(&heading_sel).next() {
        let heading_text = collapse_whitespace(&h.text().collect::<String>());
        if !heading_text.is_empty() {
            if let Some(date) = extract_iso_date(&heading_text) {
                sec.dates.push(date);
            }
            sec.text_lines.push(heading_text.clone());
            sec.heading = Some(heading_text);
        }
    }

    for t in container.select(&time_sel) {
        if let Some(dt) = t.value().attr("datetime")
            && let Some(date) = extract_iso_date(dt)
        {
            sec.dates.push(date);
        }
        let txt = collapse_whitespace(&t.text().collect::<String>());
        if let Some(date) = extract_iso_date(&txt) {
            sec.dates.push(date);
        }
    }

    for c in container.select(&code_sel) {
        let txt = c.text().collect::<String>();
        if !txt.trim().is_empty() {
            sec.code_fragments.push(txt);
        }
    }

    for a in container.select(&a_sel) {
        if let Some(href) = a.value().attr("href") {
            sec.links.push(href.to_string());
        }
    }

    for el in container.select(&text_sel) {
        if el.value().name() == "li" && el.select(&p_sel).next().is_some() {
            continue;
        }
        let line = collapse_whitespace(&el.text().collect::<String>());
        if !line.is_empty() {
            if let Some(date) = extract_iso_date(&line) {
                sec.dates.push(date);
            }
            sec.text_lines.push(line);
        }
    }

    if sec.text_lines.is_empty() {
        let fallback = collapse_whitespace(&container.text().collect::<String>());
        if !fallback.is_empty() {
            if let Some(date) = extract_iso_date(&fallback) {
                sec.dates.push(date);
            }
            sec.text_lines.push(fallback);
        }
    }

    sec
}

fn split_element_by_headings(
    container: scraper::ElementRef<'_>,
    max_sections: usize,
) -> (Vec<ExtractedSection>, bool) {
    let elem_sel =
        Selector::parse("h2, h3, h4, p, li, pre, code, time, a[href], td, th, blockquote")
            .expect("valid block selector");
    let p_sel = Selector::parse("p").expect("valid p selector");

    let mut sections = Vec::new();
    let mut current: Option<ExtractedSection> = None;
    let mut truncated = false;

    for el in container.select(&elem_sel) {
        let name = el.value().name();
        match name {
            "h2" | "h3" => {
                if let Some(done) = current.take()
                    && !section_is_empty(&done)
                {
                    if sections.len() >= max_sections {
                        truncated = true;
                        break;
                    }
                    sections.push(done);
                }
                if sections.len() >= max_sections {
                    truncated = true;
                    break;
                }
                let heading = collapse_whitespace(&el.text().collect::<String>());
                let mut next = ExtractedSection::default();
                if !heading.is_empty() {
                    if let Some(date) = extract_iso_date(&heading) {
                        next.dates.push(date);
                    }
                    next.text_lines.push(heading.clone());
                    next.heading = Some(heading);
                }
                current = Some(next);
            }
            "time" => {
                let sec = current.get_or_insert_with(ExtractedSection::default);
                if let Some(dt) = el.value().attr("datetime")
                    && let Some(date) = extract_iso_date(dt)
                {
                    sec.dates.push(date);
                }
                let txt = collapse_whitespace(&el.text().collect::<String>());
                if let Some(date) = extract_iso_date(&txt) {
                    sec.dates.push(date);
                }
            }
            "code" | "pre" => {
                let sec = current.get_or_insert_with(ExtractedSection::default);
                let txt = el.text().collect::<String>();
                if !txt.trim().is_empty() {
                    sec.code_fragments.push(txt);
                }
            }
            "a" => {
                let sec = current.get_or_insert_with(ExtractedSection::default);
                if let Some(href) = el.value().attr("href") {
                    sec.links.push(href.to_string());
                }
            }
            "li" | "p" | "h4" | "td" | "th" | "blockquote" => {
                if name == "li" && el.select(&p_sel).next().is_some() {
                    continue;
                }
                let line = collapse_whitespace(&el.text().collect::<String>());
                if !line.is_empty() {
                    let sec = current.get_or_insert_with(ExtractedSection::default);
                    if let Some(date) = extract_iso_date(&line) {
                        sec.dates.push(date);
                    }
                    sec.text_lines.push(line);
                }
            }
            _ => {}
        }
    }

    if !truncated
        && let Some(done) = current.take()
        && !section_is_empty(&done)
    {
        if sections.len() >= max_sections {
            truncated = true;
        } else {
            sections.push(done);
        }
    }

    if sections.is_empty() && !truncated && max_sections > 0 {
        let fallback = collapse_whitespace(&container.text().collect::<String>());
        if !fallback.is_empty() {
            let mut sec = ExtractedSection::default();
            if let Some(date) = extract_iso_date(&fallback) {
                sec.dates.push(date);
            }
            sec.text_lines.push(fallback);
            sections.push(sec);
        }
    }

    (sections, truncated)
}

fn section_is_empty(sec: &ExtractedSection) -> bool {
    sec.heading.is_none()
        && sec.text_lines.is_empty()
        && sec.code_fragments.is_empty()
        && sec.links.is_empty()
}

// ── Signal, candidate ID, and observation assembly ────────────────────────────

struct SectionAnalyzePolicy<'a> {
    max_follow_urls: usize,
    max_candidates_per_section: usize,
    allowed_follow_prefixes: &'a [String],
    model_id_prefixes: &'a [String],
    extract_heuristic_ids: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandidateOrigin {
    ExplicitCode,
    HeuristicText,
}

fn analyze_sections(
    response: &SourceResponse<'_>,
    base_url: &Url,
    sections: Vec<ExtractedSection>,
    policy: SectionAnalyzePolicy<'_>,
    unit_label: &str,
) -> SourceExtractionOutput {
    let mut seen_urls = HashSet::new();
    let mut follow_urls = Vec::new();
    let mut follow_truncated = false;
    let mut warnings = Vec::new();

    let mut bundles_by_id: HashMap<String, ModelObservationBundle> = HashMap::new();
    let mut bundle_order: Vec<String> = Vec::new();
    let mut any_inferred_observation = false;

    let follow_disabled = policy.max_follow_urls == 0
        || matches!(
            response.source.follow_policy,
            crate::sources::FollowLinkPolicy::None
        );

    for sec in sections {
        if !follow_disabled {
            for raw_link in &sec.links {
                if follow_urls.len() >= policy.max_follow_urls {
                    follow_truncated = true;
                    break;
                }
                if let Some(normalized) = normalize_and_filter_url(
                    raw_link,
                    base_url,
                    &response.source.allowed_hosts,
                    policy.allowed_follow_prefixes,
                ) && seen_urls.insert(normalized.clone())
                {
                    follow_urls.push(normalized);
                }
            }
        }

        let (candidates, candidates_truncated) = collect_section_candidates(&sec, &policy);
        if candidates_truncated {
            warnings.push(format!(
                "{unit_label} candidate count reached cap ({})",
                policy.max_candidates_per_section
            ));
        }

        if candidates.is_empty() {
            continue;
        }

        let single_candidate = candidates.len() == 1;
        let primary_date = sec.dates.first().cloned();
        let all_sentences = split_sentences(&sec.text_lines);

        let retrieved_date = extract_iso_date(response.retrieved_at);
        let section_table_rows =
            extract_section_table_rows(&sec.text_lines, policy.model_id_prefixes);
        let table_line_indices: HashSet<usize> =
            section_table_rows.iter().map(|row| row.line_idx).collect();

        for (model_id, origin) in candidates {
            let confidence = match origin {
                CandidateOrigin::ExplicitCode => Confidence::Inferred,
                CandidateOrigin::HeuristicText => Confidence::Unknown,
            };
            if confidence == Confidence::Inferred {
                any_inferred_observation = true;
            }

            let matched_table_row =
                match_section_table_row(&section_table_rows, &model_id, &all_sentences);

            let mentioned_as_replacement_in_table = section_table_rows.iter().any(|row| {
                matched_table_row.is_none_or(|m| m.line_idx != row.line_idx)
                    && row
                        .replacement
                        .as_deref()
                        .is_some_and(|rep| rep.eq_ignore_ascii_case(&model_id))
            });

            // Exclude pipe-table rows owned by other models, and only use prose sentences
            // where this model is not merely named as a replacement target for another model.
            let candidate_lines: Vec<String> = sec
                .text_lines
                .iter()
                .enumerate()
                .filter(|(idx, _)| {
                    !table_line_indices.contains(idx)
                        || matched_table_row.is_some_and(|row| row.line_idx == *idx)
                })
                .map(|(_, line)| line.clone())
                .collect();
            let scoped_sentences = split_sentences(&candidate_lines);
            let mentioned_as_replacement_only_prose = scoped_sentences.iter().any(|s| {
                contains_model_token(s, &model_id)
                    && is_replacement_only_sentence(s, &model_id, policy.model_id_prefixes)
            });
            let matching_sentences: Vec<String> = scoped_sentences
                .iter()
                .filter(|s| {
                    contains_model_token(s, &model_id)
                        && !is_replacement_only_sentence(s, &model_id, policy.model_id_prefixes)
                })
                .cloned()
                .collect();

            let scoped_fallback_sentences: Vec<String> = scoped_sentences
                .into_iter()
                .filter(|s| !is_replacement_only_sentence(s, &model_id, policy.model_id_prefixes))
                .collect();
            let has_direct_single_model_evidence = matched_table_row.is_some()
                || sec
                    .heading
                    .as_ref()
                    .is_some_and(|heading| contains_model_token(heading, &model_id))
                || sec.code_fragments.iter().any(|frag| {
                    tokenize_candidate_ids(frag)
                        .into_iter()
                        .any(|tok| tok.eq_ignore_ascii_case(&model_id))
                });
            let allow_single_candidate_fallback = single_candidate
                && !mentioned_as_replacement_in_table
                && !mentioned_as_replacement_only_prose
                && (table_line_indices.is_empty() || matched_table_row.is_some())
                && has_direct_single_model_evidence;

            let signal_text = if !matching_sentences.is_empty() {
                matching_sentences.join(" ")
            } else if allow_single_candidate_fallback {
                scoped_fallback_sentences.join(" ")
            } else {
                // Never reintroduce excluded table rows or replacement-only prose via fallback.
                String::new()
            };

            let prose_lifecycle = if signal_text.is_empty() {
                None
            } else {
                detect_explicit_lifecycle(&signal_text)
            };

            let preliminary_lifecycle = matched_table_row
                .and_then(|row| row.status)
                .or(prose_lifecycle);

            let (release_date, mut deprecation_date, mut sunset_date) = extract_lifecycle_dates(
                preliminary_lifecycle,
                &signal_text,
                primary_date.as_deref(),
            );

            if let Some(row_dep) = matched_table_row.and_then(|r| r.deprecation_date.clone()) {
                deprecation_date = Some(row_dep);
            }
            if let Some(row_date) = matched_table_row.and_then(|r| r.sunset_date.clone()) {
                sunset_date = Some(row_date);
            }

            let lifecycle = resolve_lifecycle_with_dates(
                preliminary_lifecycle,
                matched_table_row.and_then(|r| r.status),
                &signal_text,
                deprecation_date.as_deref(),
                sunset_date.as_deref(),
                retrieved_date.as_deref(),
            );

            let replacement = if matches!(
                lifecycle,
                Some(
                    ObservedLifecycle::Deprecating
                        | ObservedLifecycle::Deprecated
                        | ObservedLifecycle::Retired
                )
            ) {
                matched_table_row
                    .and_then(|row| row.replacement.clone())
                    .or_else(|| {
                        detect_replacement_model(&signal_text, &model_id, policy.model_id_prefixes)
                    })
            } else {
                None
            };

            let raw_excerpt_source = if !matching_sentences.is_empty() {
                matching_sentences[0].clone()
            } else if allow_single_candidate_fallback {
                let fallback_text = scoped_fallback_sentences.join(" ");
                if let Some(heading) = &sec.heading {
                    if fallback_text.is_empty() {
                        heading.clone()
                    } else {
                        format!("{heading}: {fallback_text}")
                    }
                } else {
                    fallback_text
                }
            } else {
                String::new()
            };

            let candidate_bundle = build_model_bundle(
                response,
                &model_id,
                confidence,
                lifecycle,
                release_date,
                deprecation_date,
                sunset_date,
                replacement,
                &raw_excerpt_source,
            );

            if let Some(existing) = bundles_by_id.get_mut(&model_id) {
                merge_model_bundle(existing, candidate_bundle, &mut warnings);
            } else {
                bundle_order.push(model_id.clone());
                bundles_by_id.insert(model_id, candidate_bundle);
            }
        }
    }

    if !follow_disabled && follow_truncated {
        warnings.push(format!(
            "follow URL extraction reached cap ({})",
            policy.max_follow_urls
        ));
    }

    let observations: Vec<ModelObservationBundle> = bundle_order
        .into_iter()
        .filter_map(|id| bundles_by_id.remove(&id))
        .collect();

    let coverage_claim = if observations.is_empty() || !any_inferred_observation {
        SourceCoverageClaim::CandidateDiscoveryOnly
    } else {
        SourceCoverageClaim::PartialOrSubset
    };

    let mut output = SourceExtractionOutput::new(coverage_claim);
    output.observations = observations;
    output.follow_urls = follow_urls;
    output.warnings = warnings;
    output.unsupported_fields = default_changelog_unsupported_fields();
    output
}

fn collect_section_candidates(
    sec: &ExtractedSection,
    policy: &SectionAnalyzePolicy<'_>,
) -> (Vec<(String, CandidateOrigin)>, bool) {
    let mut map: HashMap<String, CandidateOrigin> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut truncated = false;

    for frag in &sec.code_fragments {
        for token in tokenize_candidate_ids(frag) {
            if is_valid_candidate(&token, true, policy.model_id_prefixes) {
                if !map.contains_key(&token) {
                    if order.len() >= policy.max_candidates_per_section {
                        truncated = true;
                        break;
                    }
                    order.push(token.clone());
                }
                map.insert(token, CandidateOrigin::ExplicitCode);
            }
        }
        if truncated {
            break;
        }
    }

    if !truncated && policy.extract_heuristic_ids {
        for line in &sec.text_lines {
            for token in tokenize_candidate_ids(line) {
                if is_valid_candidate(&token, false, policy.model_id_prefixes)
                    && let std::collections::hash_map::Entry::Vacant(entry) = map.entry(token)
                {
                    if order.len() >= policy.max_candidates_per_section {
                        truncated = true;
                        break;
                    }
                    order.push(entry.key().clone());
                    entry.insert(CandidateOrigin::HeuristicText);
                }
            }
            if truncated {
                break;
            }
        }
    }

    let list = order
        .into_iter()
        .filter_map(|id| map.remove(&id).map(|origin| (id, origin)))
        .collect();
    (list, truncated)
}

fn tokenize_candidate_ids(text: &str) -> Vec<String> {
    text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '=' | '"' | '\'' | '(' | ')' | ',' | ';' | '{' | '}' | '[' | ']' | '`' | '<' | '>'
            )
    })
    .map(|tok| tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
    .filter(|tok| !tok.is_empty())
    .map(str::to_string)
    .collect()
}

fn is_valid_candidate(token: &str, from_code: bool, model_id_prefixes: &[String]) -> bool {
    if CHANGELOG_CODE_NOISE.contains(&token) || token.to_ascii_lowercase().ends_with("-latest") {
        return false;
    }
    if !model_id_prefixes.is_empty() {
        let matches_prefix = model_id_prefixes
            .iter()
            .any(|prefix| matches_model_prefix(token, prefix));
        if !matches_prefix {
            return false;
        }
        if from_code && token.len() >= 3 && is_clean_model_chars(token) {
            return true;
        }
    }
    looks_like_model_id(token)
}

fn matches_model_prefix(token: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return false;
    }
    if prefix.ends_with('-') || prefix.ends_with('_') || prefix.ends_with('.') {
        token.starts_with(prefix)
    } else {
        token == prefix
            || token
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with(['-', '_', '.']))
    }
}

fn is_clean_model_chars(s: &str) -> bool {
    s.len() <= 80
        && s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_'))
}

pub(crate) fn split_sentences(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        let mut start = 0usize;
        let bytes = line.as_bytes();
        for (idx, &b) in bytes.iter().enumerate() {
            if matches!(b, b'.' | b'!' | b'?') {
                let mut lookahead = idx + 1;
                while lookahead < bytes.len()
                    && matches!(bytes[lookahead], b'*' | b'"' | b'\'' | b')' | b']' | b'`')
                {
                    lookahead += 1;
                }
                let next_is_boundary =
                    lookahead == bytes.len() || bytes[lookahead].is_ascii_whitespace();
                if next_is_boundary {
                    let piece = line[start..lookahead].trim();
                    if !piece.is_empty() {
                        out.push(piece.to_string());
                    }
                    start = lookahead;
                }
            }
        }
        if start < line.len() {
            let tail = line[start..].trim();
            if !tail.is_empty() {
                out.push(tail.to_string());
            }
        }
    }
    out
}

fn contains_model_token(sentence: &str, model_id: &str) -> bool {
    contains_phrase(sentence, model_id)
}

const SCHEDULED_LIFECYCLE_KEYWORDS: &[&str] = &[
    "will be deprecated",
    "scheduled for deprecation",
    "to be deprecated",
    "upcoming deprecation",
    "deprecating",
    "will be sunset",
    "scheduled for sunset",
    "will be retired",
    "scheduled for retirement",
    "upcoming retirement",
    "to be retired",
    "tentative retirement date",
];

const COMPLETED_RETIRED_KEYWORDS: &[&str] = &[
    "has been retired",
    "was retired",
    "is retired",
    "is now retired",
    "now retired",
    "already retired",
    "has been sunset",
    "was sunset",
    "is sunset",
    "sunsetted",
    "decommissioned",
    "discontinued",
    "no longer available",
    "shut down",
];

const BARE_RETIRED_KEYWORDS: &[&str] = &[
    "retired",
    "retirement",
    "end of life",
    "end-of-life",
    "eol",
    "shutdown",
];

const DEPRECATED_KEYWORDS: &[&str] = &[
    "deprecated",
    "deprecation",
    "marked as deprecated",
    "is now deprecated",
    "has been deprecated",
    "was deprecated",
];

const NEGATED_RETIREMENT_PHRASES: &[&str] = &[
    "not retired",
    "not yet retired",
    "never retired",
    "not been retired",
];

const REPLACEMENT_MARKERS: &[&str] = &[
    "recommended replacement",
    "migrating to",
    "migrate to",
    "replaced by",
    "upgrade to",
    "switch to",
    "transition to",
    "instead use",
    "use ",
];

pub(crate) fn detect_explicit_lifecycle(text: &str) -> Option<ObservedLifecycle> {
    let lower = text.to_ascii_lowercase();
    let retirement_negated = NEGATED_RETIREMENT_PHRASES
        .iter()
        .any(|kw| contains_phrase(&lower, kw));

    // Completed retirement evidence takes precedence over generic mentions (e.g. "sunset date")
    // when retirement is not negated.
    if !retirement_negated
        && COMPLETED_RETIRED_KEYWORDS
            .iter()
            .any(|kw| contains_phrase(&lower, kw))
    {
        return Some(ObservedLifecycle::Retired);
    }

    let has_scheduled = SCHEDULED_LIFECYCLE_KEYWORDS
        .iter()
        .any(|kw| contains_phrase(&lower, kw));
    let has_deprecated = DEPRECATED_KEYWORDS
        .iter()
        .any(|kw| contains_phrase(&lower, kw));

    if has_scheduled {
        let scheduled_deprecation_only = [
            "will be deprecated",
            "scheduled for deprecation",
            "to be deprecated",
            "upcoming deprecation",
            "deprecating",
        ]
        .iter()
        .any(|kw| contains_phrase(&lower, kw));
        if has_deprecated && !scheduled_deprecation_only {
            return Some(ObservedLifecycle::Deprecated);
        }
        return Some(ObservedLifecycle::Deprecating);
    }

    if !retirement_negated
        && BARE_RETIRED_KEYWORDS
            .iter()
            .any(|kw| contains_phrase(&lower, kw))
    {
        return Some(ObservedLifecycle::Retired);
    }

    if has_deprecated {
        return Some(ObservedLifecycle::Deprecated);
    }

    const RELEASE_KEYWORDS: &[&str] = &[
        "released",
        "new model",
        "introducing",
        "announcing",
        "now available",
        "generally available",
        "general availability",
        "launched",
    ];
    if RELEASE_KEYWORDS
        .iter()
        .any(|kw| contains_phrase(&lower, kw))
    {
        return Some(ObservedLifecycle::Active);
    }

    None
}

fn resolve_lifecycle_with_dates(
    preliminary: Option<ObservedLifecycle>,
    row_status: Option<ObservedLifecycle>,
    signal_text: &str,
    deprecation_date: Option<&str>,
    sunset_date: Option<&str>,
    retrieved_date: Option<&str>,
) -> Option<ObservedLifecycle> {
    let Some(today) = retrieved_date else {
        return preliminary;
    };

    let lower = signal_text.to_ascii_lowercase();
    let has_deprecated = DEPRECATED_KEYWORDS
        .iter()
        .any(|kw| contains_phrase(&lower, kw));

    if let Some(status) = row_status {
        return match status {
            ObservedLifecycle::Retired if sunset_date.is_some_and(|s| s > today) => {
                if has_deprecated || deprecation_date.is_some_and(|d| d <= today) {
                    Some(ObservedLifecycle::Deprecated)
                } else {
                    Some(ObservedLifecycle::Deprecating)
                }
            }
            other => Some(other),
        };
    }

    match preliminary {
        Some(ObservedLifecycle::Retired) => {
            if sunset_date.is_some_and(|s| s > today) {
                if has_deprecated || deprecation_date.is_some_and(|d| d <= today) {
                    Some(ObservedLifecycle::Deprecated)
                } else {
                    Some(ObservedLifecycle::Deprecating)
                }
            } else {
                Some(ObservedLifecycle::Retired)
            }
        }
        Some(ObservedLifecycle::Deprecating) => {
            let dep_only_schedule = [
                "will be deprecated",
                "scheduled for deprecation",
                "to be deprecated",
                "upcoming deprecation",
            ]
            .iter()
            .any(|kw| contains_phrase(&lower, kw));
            if !dep_only_schedule
                && sunset_date.is_some_and(|s| s <= today)
                && !NEGATED_RETIREMENT_PHRASES
                    .iter()
                    .any(|kw| contains_phrase(&lower, kw))
            {
                Some(ObservedLifecycle::Retired)
            } else if deprecation_date.is_some_and(|d| d <= today)
                && sunset_date.is_none_or(|s| s > today)
            {
                Some(ObservedLifecycle::Deprecated)
            } else {
                Some(ObservedLifecycle::Deprecating)
            }
        }
        other => other,
    }
}

struct SectionTableRow {
    line_idx: usize,
    model_ids: Vec<String>,
    status: Option<ObservedLifecycle>,
    deprecation_date: Option<String>,
    sunset_date: Option<String>,
    replacement: Option<String>,
}

fn is_valid_replacement_token(
    token: &str,
    excluded_ids: &[String],
    model_id_prefixes: &[String],
) -> bool {
    if excluded_ids.iter().any(|m| m.eq_ignore_ascii_case(token)) {
        return false;
    }
    if CHANGELOG_CODE_NOISE.contains(&token) || token.ends_with("-latest") {
        return false;
    }
    if !model_id_prefixes.is_empty()
        && model_id_prefixes.iter().any(|p| p == token)
        && is_clean_model_chars(token)
    {
        return true;
    }
    is_valid_candidate(token, false, model_id_prefixes)
}

fn extract_section_table_rows(
    lines: &[String],
    model_id_prefixes: &[String],
) -> Vec<SectionTableRow> {
    let mut header_model_col: Option<usize> = None;
    let mut header_status_col: Option<usize> = None;
    let mut header_rep_col: Option<usize> = None;
    let mut header_dep_date_col: Option<usize> = None;
    let mut header_date_col: Option<usize> = None;
    let mut rows = Vec::new();

    for (line_idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            header_model_col = None;
            header_status_col = None;
            header_rep_col = None;
            header_dep_date_col = None;
            header_date_col = None;
            continue;
        }
        let raw_cells: Vec<String> = trimmed
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().trim_matches('`').to_string())
            .collect();
        let lower_cells: Vec<String> = raw_cells.iter().map(|c| c.to_ascii_lowercase()).collect();
        if lower_cells.is_empty()
            || lower_cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
        {
            continue;
        }
        if let Some(m_idx) = header_model_col {
            if let Some(m_cell) = raw_cells.get(m_idx) {
                let model_ids: Vec<String> = tokenize_candidate_ids(m_cell)
                    .into_iter()
                    .filter(|tok| is_valid_candidate(tok, true, model_id_prefixes))
                    .collect();
                if !model_ids.is_empty() {
                    let status = header_status_col
                        .and_then(|s_idx| lower_cells.get(s_idx))
                        .and_then(|s_cell| {
                            let trimmed = s_cell.trim();
                            if trimmed == "active" {
                                Some(ObservedLifecycle::Active)
                            } else {
                                detect_explicit_lifecycle(trimmed)
                            }
                        });
                    let deprecation_date = header_dep_date_col
                        .and_then(|d_idx| raw_cells.get(d_idx))
                        .and_then(|d_cell| extract_iso_date(d_cell));
                    let replacement = header_rep_col
                        .and_then(|r_idx| raw_cells.get(r_idx))
                        .and_then(|r_cell| {
                            tokenize_candidate_ids(r_cell).into_iter().find(|r_id| {
                                is_valid_replacement_token(r_id, &model_ids, model_id_prefixes)
                            })
                        });
                    let sunset_date = header_date_col
                        .and_then(|d_idx| raw_cells.get(d_idx))
                        .filter(|d_cell| {
                            let low = d_cell.to_ascii_lowercase();
                            !low.contains("not sooner than")
                                && !low.contains("to be announced")
                                && low.trim() != "tba"
                                && low.trim() != "tbd"
                                && low.trim() != "n/a"
                        })
                        .and_then(|d_cell| extract_iso_date(d_cell));
                    rows.push(SectionTableRow {
                        line_idx,
                        model_ids,
                        status,
                        deprecation_date,
                        sunset_date,
                        replacement,
                    });
                }
            }
            continue;
        }

        let m_col = lower_cells
            .iter()
            .position(|c| c.contains("deprecated model") || c == "model" || c == "api model name");
        let s_col = lower_cells
            .iter()
            .position(|c| c == "status" || c == "state" || c.contains("model status"));
        let r_col = lower_cells
            .iter()
            .position(|c| c.contains("replacement") || c.contains("migrate to"));
        let dep_col = lower_cells
            .iter()
            .position(|c| c.contains("deprecation date") || c == "deprecated");
        let d_col = lower_cells
            .iter()
            .position(|c| c.contains("retirement date") || c.contains("sunset date"));
        if m_col.is_some()
            && (r_col.is_some() || d_col.is_some() || dep_col.is_some() || s_col.is_some())
        {
            header_model_col = m_col;
            header_status_col = s_col;
            header_rep_col = r_col;
            header_dep_date_col = dep_col;
            header_date_col = d_col;
        }
    }

    rows
}

fn strip_trailing_ymd_date(id: &str) -> Option<&str> {
    let bytes = id.as_bytes();
    if bytes.len() <= 9 {
        return None;
    }
    let sep_idx = bytes.len() - 9;
    if bytes[sep_idx] != b'-' {
        return None;
    }
    let date_part = &id[sep_idx + 1..];
    if date_part.bytes().all(|b| b.is_ascii_digit()) {
        let year: u16 = date_part[0..4].parse().ok()?;
        let month: u8 = date_part[4..6].parse().ok()?;
        let day: u8 = date_part[6..8].parse().ok()?;
        if is_valid_ymd(year, month, day) {
            return Some(&id[..sep_idx]);
        }
    }
    None
}

fn match_section_table_row<'a>(
    rows: &'a [SectionTableRow],
    model_id: &str,
    section_sentences: &[String],
) -> Option<&'a SectionTableRow> {
    if let Some(exact) = rows.iter().find(|row| {
        row.model_ids
            .iter()
            .any(|id| id.eq_ignore_ascii_case(model_id))
    }) {
        return Some(exact);
    }

    // Never match an unrelated single table row. Only fall back to a dated variant row
    // (`<model_id>-YYYYMMDD`) when prose explicitly states an undated/alias relationship.
    let alias_sentences: Vec<String> = section_sentences
        .iter()
        .filter(|s| contains_model_token(s, model_id))
        .filter(|s| {
            let lower = s.to_ascii_lowercase();
            contains_phrase(&lower, "without a date")
                || contains_phrase(&lower, "undated")
                || contains_phrase(&lower, "alias")
                || contains_phrase(&lower, "points to")
                || contains_phrase(&lower, "same model")
        })
        .cloned()
        .collect();
    if alias_sentences.is_empty() {
        return None;
    }

    let dated_matches: Vec<&SectionTableRow> = rows
        .iter()
        .filter(|row| {
            row.model_ids.iter().any(|id| {
                strip_trailing_ymd_date(id).is_some_and(|base| base.eq_ignore_ascii_case(model_id))
            })
        })
        .collect();

    if dated_matches.len() == 1 {
        return Some(dated_matches[0]);
    }

    // Multiple dated snapshots exist: resolve only if prose names an unambiguous snapshot ID.
    let explicit_matches: Vec<&SectionTableRow> = dated_matches
        .into_iter()
        .filter(|row| {
            row.model_ids.iter().any(|id| {
                strip_trailing_ymd_date(id).is_some_and(|base| base.eq_ignore_ascii_case(model_id))
                    && alias_sentences.iter().any(|s| contains_model_token(s, id))
            })
        })
        .collect();
    if explicit_matches.len() == 1 {
        Some(explicit_matches[0])
    } else {
        None
    }
}

fn is_negated_use_marker(lower: &str, rel_pos: usize, marker: &str) -> bool {
    if marker != "use " {
        return false;
    }
    let prefix = lower[..rel_pos].trim_end();
    prefix.ends_with("not")
        || prefix.ends_with("don't")
        || prefix.ends_with("never")
        || prefix.ends_with("avoid")
        || prefix.ends_with("stop")
}

fn is_replacement_only_sentence(
    sentence: &str,
    model_id: &str,
    model_id_prefixes: &[String],
) -> bool {
    let lower = sentence.to_ascii_lowercase();
    let excluded = Vec::new();
    let mut earliest_marker: Option<usize> = None;

    for marker in REPLACEMENT_MARKERS {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(marker) {
            let marker_pos = search_from + rel;
            let after_idx = marker_pos + marker.len();
            if after_idx < sentence.len() && !is_negated_use_marker(&lower, marker_pos, marker) {
                let tail = &sentence[after_idx..];
                let mentions_as_rep = tokenize_candidate_ids(tail).into_iter().take(6).any(|tok| {
                    tok.eq_ignore_ascii_case(model_id)
                        && is_valid_replacement_token(&tok, &excluded, model_id_prefixes)
                });
                if mentions_as_rep {
                    earliest_marker = Some(match earliest_marker {
                        Some(prev) => prev.min(marker_pos),
                        None => marker_pos,
                    });
                    break;
                }
            }
            search_from = after_idx;
        }
    }

    let Some(marker_pos) = earliest_marker else {
        return false;
    };

    !contains_model_token(&sentence[..marker_pos], model_id)
}

fn detect_replacement_model(
    text: &str,
    current_model_id: &str,
    model_id_prefixes: &[String],
) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let excluded = [current_model_id.to_string()];

    for marker in REPLACEMENT_MARKERS {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(marker) {
            let marker_pos = search_from + rel;
            let after_idx = marker_pos + marker.len();
            if after_idx < text.len() && !is_negated_use_marker(&lower, marker_pos, marker) {
                let tail = &text[after_idx..];
                for tok in tokenize_candidate_ids(tail).into_iter().take(4) {
                    if is_valid_replacement_token(&tok, &excluded, model_id_prefixes) {
                        return Some(tok);
                    }
                }
            }
            search_from = after_idx;
        }
    }
    None
}

fn extract_lifecycle_dates(
    lifecycle: Option<ObservedLifecycle>,
    signal_text: &str,
    section_date: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let Some(status) = lifecycle else {
        return (None, None, None);
    };

    let release_date = match status {
        ObservedLifecycle::Active => section_date.map(str::to_string),
        _ => None,
    };

    let deprecation_date = extract_keyword_date(signal_text, &["deprecat"]).or_else(|| {
        if matches!(status, ObservedLifecycle::Deprecated) {
            section_date.map(str::to_string)
        } else {
            None
        }
    });

    let sunset_date = extract_keyword_date(
        signal_text,
        &[
            "sunset",
            "retire",
            "end of life",
            "end-of-life",
            "shut down",
            "shutdown",
            "removed on",
        ],
    )
    .or_else(|| {
        if matches!(status, ObservedLifecycle::Retired) {
            section_date.map(str::to_string)
        } else {
            None
        }
    });

    (release_date, deprecation_date, sunset_date)
}

fn extract_keyword_date(text: &str, keywords: &[&str]) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for kw in keywords {
        if let Some(pos) = lower.find(kw) {
            let end = (pos + 96).min(text.len());
            let mut safe_end = end;
            while safe_end > pos && !text.is_char_boundary(safe_end) {
                safe_end -= 1;
            }
            if let Some(date) = extract_iso_date(&text[pos..safe_end]) {
                return Some(date);
            }
        }
    }
    None
}

pub(crate) fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    if phrase.is_empty() {
        return false;
    }
    let h_bytes = haystack.as_bytes();
    let p_len = phrase.len();
    let mut start = 0usize;

    while start + p_len <= h_bytes.len() {
        let Some(rel) = haystack[start..].find(phrase) else {
            return false;
        };
        let pos = start + rel;
        let left_ok = pos == 0 || !is_word_char(h_bytes[pos - 1]);
        let right_idx = pos + p_len;
        let right_ok = right_idx == h_bytes.len() || !is_word_char(h_bytes[right_idx]);
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
        while start < h_bytes.len() && !haystack.is_char_boundary(start) {
            start += 1;
        }
    }
    false
}

const fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

fn make_observed_field<T>(
    response: &SourceResponse<'_>,
    state: FieldState<T>,
    raw_excerpt: Option<&str>,
    confidence: Confidence,
    unsupported_reason: Option<String>,
) -> ObservedField<T> {
    ObservedField {
        state,
        raw_excerpt: raw_excerpt.map(bound_excerpt).filter(|s| !s.is_empty()),
        source_id: response.source.source_id.clone(),
        source_url: response.final_url.to_string(),
        source_kind: response.source.kind,
        retrieved_at: response.retrieved_at.to_string(),
        parser_id: response.source.parser_id.clone(),
        parser_version: response.source.parser_version.clone(),
        confidence,
        unsupported_reason,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_model_bundle(
    response: &SourceResponse<'_>,
    model_id: &str,
    confidence: Confidence,
    lifecycle: Option<ObservedLifecycle>,
    release_date: Option<String>,
    deprecation_date: Option<String>,
    sunset_date: Option<String>,
    replacement: Option<String>,
    raw_excerpt: &str,
) -> ModelObservationBundle {
    let excerpt = if raw_excerpt.trim().is_empty() {
        None
    } else {
        Some(raw_excerpt)
    };

    ModelObservationBundle {
        provider: response.source.provider_id.clone(),
        model_id: model_id.to_string(),
        source_id: response.source.source_id.clone(),
        source_url: response.final_url.to_string(),
        source_kind: response.source.kind,
        retrieved_at: response.retrieved_at.to_string(),
        parser_id: response.source.parser_id.clone(),
        parser_version: response.source.parser_version.clone(),
        display_name: None,
        model_family: None,
        aliases: Vec::new(),
        replacement: replacement.map(|rep| {
            make_observed_field(response, FieldState::Known(rep), excerpt, confidence, None)
        }),
        context_window: None,
        max_output_tokens: None,
        lifecycle_status: lifecycle.map(|status| {
            make_observed_field(
                response,
                FieldState::Known(status),
                excerpt,
                confidence,
                None,
            )
        }),
        release_date: release_date.map(|d| {
            make_observed_field(response, FieldState::Known(d), excerpt, confidence, None)
        }),
        deprecation_date: deprecation_date.map(|d| {
            make_observed_field(response, FieldState::Known(d), excerpt, confidence, None)
        }),
        sunset_date: sunset_date.map(|d| {
            make_observed_field(response, FieldState::Known(d), excerpt, confidence, None)
        }),
        modalities: None,
        capabilities: Vec::new(),
        parameters: None,
        endpoint_family: None,
        supported_endpoint_families: None,
        decision_api: None,
        pricing_dimensions: Vec::new(),
        creator_attribution: None,
        unsupported_fields: default_changelog_unsupported_fields(),
    }
}

fn merge_model_bundle(
    existing: &mut ModelObservationBundle,
    incoming: ModelObservationBundle,
    warnings: &mut Vec<String>,
) {
    if existing.replacement.is_none() {
        existing.replacement = incoming.replacement;
    }
    if existing.release_date.is_none() {
        existing.release_date = incoming.release_date;
    }
    if existing.deprecation_date.is_none() {
        existing.deprecation_date = incoming.deprecation_date;
    }
    if existing.sunset_date.is_none() {
        existing.sunset_date = incoming.sunset_date;
    }

    match (&existing.lifecycle_status, incoming.lifecycle_status) {
        (None, Some(new_lc)) => {
            existing.lifecycle_status = Some(new_lc);
        }
        (Some(cur_lc), Some(new_lc)) => {
            if let (FieldState::Known(cur), FieldState::Known(next)) =
                (&cur_lc.state, &new_lc.state)
                && cur != next
            {
                if lifecycle_severity(*next) > lifecycle_severity(*cur) {
                    existing.lifecycle_status = Some(new_lc);
                } else {
                    warnings.push(format!(
                        "multiple changelog entries mention '{}' with differing lifecycle signals ({cur:?} vs {next:?})",
                        existing.model_id
                    ));
                }
            }
        }
        _ => {}
    }
}

const fn lifecycle_severity(status: ObservedLifecycle) -> u8 {
    match status {
        ObservedLifecycle::Unknown => 0,
        ObservedLifecycle::Active => 1,
        ObservedLifecycle::Deprecating => 2,
        ObservedLifecycle::Deprecated => 3,
        ObservedLifecycle::Retired => 4,
    }
}

fn default_changelog_unsupported_fields() -> Vec<(FieldCapability, String)> {
    vec![
        (
            FieldCapability::ContextWindow,
            "changelog/feed source does not provide structured context_window".to_string(),
        ),
        (
            FieldCapability::MaxOutputTokens,
            "changelog/feed source does not provide structured max_output_tokens".to_string(),
        ),
        (
            FieldCapability::Modalities,
            "changelog/feed source does not provide structured modalities".to_string(),
        ),
        (
            FieldCapability::Capabilities,
            "changelog/feed source does not provide structured capabilities".to_string(),
        ),
        (
            FieldCapability::Parameters,
            "changelog/feed source does not provide structured parameters".to_string(),
        ),
        (
            FieldCapability::EndpointFamily,
            "changelog/feed source does not provide structured endpoint_family".to_string(),
        ),
        (
            FieldCapability::SupportedEndpointFamilies,
            "changelog/feed source does not provide structured supported_endpoint_families"
                .to_string(),
        ),
        (
            FieldCapability::DecisionApi,
            "changelog/feed source does not provide structured decision_api".to_string(),
        ),
        (
            FieldCapability::Pricing,
            "changelog/feed source does not provide structured pricing".to_string(),
        ),
    ]
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

// ── Pure-Rust date normalization (ISO-8601, RFC 2822, Month DD YYYY) ──────────

pub(crate) fn extract_iso_date(text: &str) -> Option<String> {
    if let Some(iso) = find_iso_ymd(text) {
        return Some(iso);
    }
    if let Some(rfc_or_dmy) = find_day_month_year(text) {
        return Some(rfc_or_dmy);
    }
    find_month_day_year(text)
}

fn find_iso_ymd(text: &str) -> Option<String> {
    let b = text.as_bytes();
    if b.len() < 10 {
        return None;
    }
    for i in 0..=b.len() - 10 {
        if b[i + 4] != b'-' || b[i + 7] != b'-' {
            continue;
        }
        if !b[i..i + 4].iter().all(u8::is_ascii_digit)
            || !b[i + 5..i + 7].iter().all(u8::is_ascii_digit)
            || !b[i + 8..i + 10].iter().all(u8::is_ascii_digit)
        {
            continue;
        }
        // Reject embedded dates inside model IDs such as `sonic-2-2025-03-07`.
        let left_ok = i == 0
            || !matches!(b[i - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.');
        let right_ok = i + 10 == b.len()
            || !matches!(b[i + 10], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.')
            || b[i + 10] == b'T';
        if !left_ok || !right_ok {
            continue;
        }
        let year: u16 = text[i..i + 4].parse().ok()?;
        let month: u8 = text[i + 5..i + 7].parse().ok()?;
        let day: u8 = text[i + 8..i + 10].parse().ok()?;
        if is_valid_ymd(year, month, day) {
            return Some(format!("{year:04}-{month:02}-{day:02}"));
        }
    }
    None
}

fn find_day_month_year(text: &str) -> Option<String> {
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')'))
        .map(|s| {
            s.trim_matches(|c: char| {
                matches!(
                    c,
                    '*' | '`' | '"' | '\'' | '[' | ']' | '.' | ':' | '!' | '?'
                )
            })
        })
        .filter(|s| !s.is_empty())
        .collect();
    for win in tokens.windows(3) {
        if let (Ok(day), Some(month), Ok(year)) = (
            win[0].parse::<u8>(),
            parse_month_name(win[1]),
            win[2].parse::<u16>(),
        ) && is_valid_ymd(year, month, day)
        {
            return Some(format!("{year:04}-{month:02}-{day:02}"));
        }
    }
    None
}

fn find_month_day_year(text: &str) -> Option<String> {
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')'))
        .map(|s| {
            s.trim_matches(|c: char| {
                matches!(
                    c,
                    '*' | '`' | '"' | '\'' | '[' | ']' | '.' | ':' | '!' | '?'
                )
            })
        })
        .filter(|s| !s.is_empty())
        .collect();
    for win in tokens.windows(3) {
        let day_clean = win[1]
            .trim_end_matches("st")
            .trim_end_matches("nd")
            .trim_end_matches("rd")
            .trim_end_matches("th");
        if let (Some(month), Ok(day), Ok(year)) = (
            parse_month_name(win[0]),
            day_clean.parse::<u8>(),
            win[2].parse::<u16>(),
        ) && is_valid_ymd(year, month, day)
        {
            return Some(format!("{year:04}-{month:02}-{day:02}"));
        }
    }
    None
}

fn parse_month_name(s: &str) -> Option<u8> {
    match s.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn is_valid_ymd(year: u16, month: u8, day: u8) -> bool {
    (1990..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
}

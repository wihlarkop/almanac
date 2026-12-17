use crate::adapters::feeds::{
    ChangelogExtractConfig, contains_phrase, detect_explicit_lifecycle, extract_changelog_entries,
    extract_iso_date, split_sentences,
};
use crate::model::ScrapedModel;
use crate::observation::{
    Confidence, CreatorAttribution, FieldState, ModelObservationBundle, ObservedDecisionApi,
    ObservedField, ObservedLifecycle, ObservedModalities, PricingDimensionObservation,
    bound_excerpt,
};
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingQualifiers, BillingScale, BillingUnitKind,
    ComponentState, Denomination, ExactDecimal, PricingModality, SellerRole,
};
use crate::sources::{
    FieldCapability, FollowLinkPolicy, ProviderSourceAdapter, SourceAuthority, SourceCoverageClaim,
    SourceCoverageExpectation, SourceDescriptor, SourceDisposition, SourceExtractionOutput,
    SourceKind, SourceResponse,
};
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_markdown_models;
use anyhow::Result;
use std::collections::HashSet;

const HUME_PROVIDER_ID: &str = "hume";
const HUME_AUDIO_DECISIONS_ID: &str = "audio-decisions";
const HUME_PARSER_ID: &str = "hume_audio_decisions_docs";
const HUME_PARSER_VERSION: &str = "0.1.0";

const LLMS_TXT_URL: &str = "https://dev.hume.ai/audio-decisions/llms.txt";
const OVERVIEW_MD_URL: &str = "https://dev.hume.ai/audio-decisions/docs/overview.md";
const BILLING_MD_URL: &str = "https://dev.hume.ai/audio-decisions/docs/billing.md";
const LIMITS_MD_URL: &str = "https://dev.hume.ai/audio-decisions/docs/limits-and-errors.md";
const RETIRED_VOICE_MD_URL: &str = "https://dev.hume.ai/home/support/retired-voice-apis.md";

pub struct HumeSpider;

fn normalize_hume_id(id: &str) -> Option<String> {
    let trimmed = id.trim_end_matches('.').to_ascii_lowercase();
    let normalized = if let Some(rest) = trimmed.strip_prefix("evi-") {
        if rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            format!("hume-evi-{rest}")
        } else {
            return None;
        }
    } else if trimmed.starts_with("hume-evi-") || trimmed.starts_with("octave-tts-") {
        trimmed
    } else {
        return None;
    };

    if normalized.ends_with("-latest")
        || matches!(normalized.as_str(), "hume-evi-api" | "hume-evi-docs")
    {
        return None;
    }

    Some(normalized)
}

impl Spider for HumeSpider {
    fn name(&self) -> &str {
        HUME_PROVIDER_ID
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            LLMS_TXT_URL.into(),
            OVERVIEW_MD_URL.into(),
            BILLING_MD_URL.into(),
            RETIRED_VOICE_MD_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        // Emit `audio-decisions` from `billing.md` as candidate discovery only;
        // flat pricing stays None so legacy spider never guesses from arbitrary `$` matches.
        if res.url == BILLING_MD_URL && seen.insert(HUME_AUDIO_DECISIONS_ID.to_string()) {
            models.push(ScrapedModel {
                id: HUME_AUDIO_DECISIONS_ID.into(),
                provider: HUME_PROVIDER_ID.into(),
                source_url: res.url.into(),
                ..Default::default()
            });
        }

        for mut m in extract_markdown_models(
            res.body,
            HUME_PROVIDER_ID,
            res.url,
            &["hume-evi-", "octave-tts-", "evi-"],
        ) {
            if let Some(id) = normalize_hume_id(&m.id)
                && seen.insert(id.clone())
            {
                m.id = id;
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

/// Typed `ProviderSourceAdapter` for Hume AI's Audio Decisions API documentation
/// and retired voice API announcements.
pub struct HumeAudioDecisionsAdapter;

impl HumeAudioDecisionsAdapter {
    fn creator_attribution() -> CreatorAttribution {
        CreatorAttribution {
            claimed_creator: HUME_PROVIDER_ID.to_string(),
            authority: SourceAuthority::FirstPartyCreator,
            evidence_url: OVERVIEW_MD_URL.to_string(),
            note: Some(
                "Hume AI is the first-party creator of the Audio Decisions API (POST /v0/decisions/file)."
                    .to_string(),
            ),
        }
    }
}

impl ProviderSourceAdapter for HumeAudioDecisionsAdapter {
    fn adapter_id(&self) -> &str {
        "hume_audio_decisions"
    }

    fn provider_id(&self) -> &str {
        HUME_PROVIDER_ID
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        vec![
            SourceDescriptor {
                source_id: "hume_audio_decisions_overview".to_string(),
                provider_id: HUME_PROVIDER_ID.to_string(),
                url: OVERVIEW_MD_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![
                    FieldCapability::ModelId,
                    FieldCapability::DisplayName,
                    FieldCapability::LifecycleStatus,
                    FieldCapability::Modalities,
                    FieldCapability::Capabilities,
                    FieldCapability::EndpointFamily,
                    FieldCapability::DecisionApi,
                ],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: HUME_PARSER_ID.to_string(),
                parser_version: HUME_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["dev.hume.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "hume_audio_decisions_billing".to_string(),
                provider_id: HUME_PROVIDER_ID.to_string(),
                url: BILLING_MD_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![FieldCapability::ModelId, FieldCapability::Pricing],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: HUME_PARSER_ID.to_string(),
                parser_version: HUME_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["dev.hume.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PricingOnly,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "hume_audio_decisions_limits".to_string(),
                provider_id: HUME_PROVIDER_ID.to_string(),
                url: LIMITS_MD_URL.to_string(),
                kind: SourceKind::StructuredDocs,
                declared_capabilities: vec![FieldCapability::ModelId, FieldCapability::DecisionApi],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: HUME_PARSER_ID.to_string(),
                parser_version: HUME_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["dev.hume.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::DetailCard,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
            SourceDescriptor {
                source_id: "hume_retired_voice_apis".to_string(),
                provider_id: HUME_PROVIDER_ID.to_string(),
                url: RETIRED_VOICE_MD_URL.to_string(),
                kind: SourceKind::OfficialChangelog,
                declared_capabilities: vec![
                    FieldCapability::ModelId,
                    FieldCapability::LifecycleStatus,
                    FieldCapability::SunsetDate,
                ],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: HUME_PARSER_ID.to_string(),
                parser_version: HUME_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["dev.hume.ai".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::LifecycleChangelog,
                follow_policy: FollowLinkPolicy::None,
                disposition: SourceDisposition::Active,
                request_headers: Vec::new(),
            },
        ]
    }

    async fn extract(&self, response: &SourceResponse<'_>) -> Result<SourceExtractionOutput> {
        if !response.is_extractable() {
            return Ok(
                SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                    "Hume docs response returned non-success HTTP status {} for {}",
                    response.status_code,
                    hume_effective_url(response)
                )),
            );
        }

        let url = hume_effective_url(response);
        if response.source.kind == SourceKind::OfficialChangelog
            || url.contains("retired-voice-apis")
        {
            let mut out = extract_changelog_entries(
                response,
                &ChangelogExtractConfig {
                    max_follow_urls: 0,
                    model_id_prefixes: vec![
                        "hume-evi-".to_string(),
                        "octave-tts-".to_string(),
                        "evi-".to_string(),
                    ],
                    extract_heuristic_ids: false,
                    ..Default::default()
                },
            )?;
            let lines: Vec<String> = response
                .body
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            let sentences = split_sentences(&lines);
            let retrieved_date = extract_iso_date(response.retrieved_at);

            for (model_id, needle) in [("octave-tts-2", "octave 2"), ("hume-evi-3", "evi 3")] {
                if out.observations.iter().any(|b| b.model_id == model_id) {
                    continue;
                }
                if let Some((sentence, effective_status, deprecation_date, sunset_date)) =
                    sentences.iter().find_map(|sentence| {
                        extract_sentence_retirement(sentence, needle, retrieved_date.as_deref())
                    })
                {
                    let mut bundle = hume_empty_bundle(response);
                    bundle.model_id = model_id.to_string();
                    bundle.lifecycle_status = Some(hume_field(
                        response,
                        FieldState::Known(effective_status),
                        Some(sentence),
                        Confidence::Official,
                        None,
                    ));
                    if let Some(dep_date) = deprecation_date {
                        bundle.deprecation_date = Some(hume_field(
                            response,
                            FieldState::Known(dep_date),
                            Some(sentence),
                            Confidence::Official,
                            None,
                        ));
                    }
                    bundle.sunset_date = Some(hume_field(
                        response,
                        FieldState::Known(sunset_date),
                        Some(sentence),
                        Confidence::Official,
                        None,
                    ));
                    out.observations.push(bundle);
                }
            }
            return Ok(out);
        }

        if response.source.source_id == "hume_audio_decisions_overview"
            || url.contains("/audio-decisions/docs/overview")
        {
            return Ok(extract_hume_overview(response));
        }

        if response.source.source_id == "hume_audio_decisions_limits"
            || url.contains("/audio-decisions/docs/limits-and-errors")
        {
            return Ok(extract_hume_limits(response));
        }

        if response.source.source_id == "hume_audio_decisions_billing"
            || url.contains("/audio-decisions/docs/billing")
        {
            return Ok(extract_hume_billing(response));
        }

        Ok(
            SourceExtractionOutput::new(SourceCoverageClaim::Unverified).with_warning(format!(
                "unrecognized Hume Audio Decisions source '{}' ({url})",
                response.source.source_id
            )),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClauseDateKind {
    Deprecation,
    Retirement,
    NonLifecycle,
}

fn find_char_boundary_up_to(s: &str, max_byte: usize) -> usize {
    let mut idx = max_byte.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn split_contrasting_clauses(sentence: &str) -> Vec<String> {
    let mut out = Vec::new();
    for semi_part in sentence.split(';') {
        let trimmed = semi_part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut cursor = 0usize;
        let lower = trimmed.to_ascii_lowercase();
        while cursor < trimmed.len() {
            let rest = &lower[cursor..];
            let next_contrast = [
                ", while ",
                ", whereas ",
                ", however ",
                ", although ",
                ", but ",
                " while ",
                " whereas ",
                " however ",
                " although ",
                " but ",
            ]
            .iter()
            .filter_map(|sep| rest.find(sep).map(|pos| (pos, sep.len())))
            .min_by_key(|(pos, _)| *pos);

            let next_and = [", and ", " and "]
                .iter()
                .filter_map(|sep| rest.find(sep).map(|pos| (pos, sep.len())))
                .filter(|(pos, sep_len)| {
                    let left = &rest[..*pos];
                    let right = &rest[*pos + *sep_len..];
                    clause_has_lifecycle_predicate(left)
                        && clause_names_hume_model(right)
                        && clause_has_lifecycle_predicate(right)
                })
                .min_by_key(|(pos, _)| *pos);

            let split_at = match (next_contrast, next_and) {
                (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };

            if let Some((pos, sep_len)) = split_at {
                let piece = trimmed[cursor..cursor + pos].trim();
                if !piece.is_empty() {
                    out.push(piece.to_string());
                }
                cursor += pos + sep_len;
            } else {
                let tail = trimmed[cursor..].trim();
                if !tail.is_empty() {
                    out.push(tail.to_string());
                }
                break;
            }
        }
    }
    out
}

fn clause_names_hume_model(lower: &str) -> bool {
    contains_phrase(lower, "octave") || contains_phrase(lower, "evi")
}

fn clause_has_lifecycle_predicate(lower: &str) -> bool {
    [
        "retired",
        "retire",
        "retirement",
        "deprecated",
        "deprecate",
        "deprecation",
        "sunset",
        "sunsetted",
        "discontinued",
        "decommissioned",
        "active",
        "supported",
        "available",
        "remain",
        "remains",
        "continue",
        "continues",
        "stay",
        "stays",
        "unaffected",
        "was",
        "were",
        "is",
        "are",
        "has been",
        "will be",
    ]
    .iter()
    .any(|kw| contains_phrase(lower, kw))
}

fn trim_date_token_bounds(clean_lower: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    if start >= end
        || end > clean_lower.len()
        || !clean_lower.is_char_boundary(start)
        || !clean_lower.is_char_boundary(end)
    {
        return None;
    }
    let slice = &clean_lower[start..end];
    let lead = slice
        .char_indices()
        .find(|&(_, c)| !matches!(c, '.' | ':' | '!' | '?' | '[' | ']' | '"' | '\''))
        .map(|(idx, _)| idx)?;
    let trimmed = &slice[lead..];
    let trail_len = trimmed
        .trim_end_matches(|c: char| matches!(c, '.' | ':' | '!' | '?' | '[' | ']' | '"' | '\''))
        .len();
    if trail_len == 0 {
        return None;
    }
    let d_start = start + lead;
    let d_end = d_start + trail_len;
    if d_start < d_end
        && clean_lower.is_char_boundary(d_start)
        && clean_lower.is_char_boundary(d_end)
    {
        Some((d_start, d_end))
    } else {
        None
    }
}

fn find_dates_with_spans(clean_lower: &str) -> Vec<(String, usize, usize)> {
    let mut token_spans: Vec<(usize, usize)> = Vec::new();
    let mut tok_start: Option<usize> = None;
    for (idx, ch) in clean_lower.char_indices() {
        let is_sep = ch.is_whitespace() || matches!(ch, ',' | ';' | '(' | ')');
        if is_sep {
            if let Some(start) = tok_start.take() {
                token_spans.push((start, idx));
            }
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }
    if let Some(start) = tok_start {
        token_spans.push((start, clean_lower.len()));
    }

    let single_iso: Vec<Option<(String, usize, usize)>> = token_spans
        .iter()
        .map(|&(start, end)| {
            let (d_start, d_end) = trim_date_token_bounds(clean_lower, start, end)?;
            let tok = &clean_lower[d_start..d_end];
            if tok.len() >= 10 {
                extract_iso_date(tok).map(|iso| (iso, d_start, d_end))
            } else {
                None
            }
        })
        .collect();

    let mut found: Vec<(String, usize, usize)> = Vec::new();
    let mut idx = 0usize;
    while idx < token_spans.len() {
        let prev_end = found.last().map_or(0, |(_, _, end)| *end);
        if let Some((iso, d_start, d_end)) = &single_iso[idx] {
            if *d_start >= prev_end && *d_start < *d_end && *d_end <= clean_lower.len() {
                found.push((iso.clone(), *d_start, *d_end));
            }
            idx += 1;
            continue;
        }
        if idx + 2 < token_spans.len()
            && single_iso[idx + 1].is_none()
            && single_iso[idx + 2].is_none()
        {
            let w_start = token_spans[idx].0;
            let w_end = token_spans[idx + 2].1;
            if w_start >= prev_end
                && w_start < w_end
                && w_end <= clean_lower.len()
                && clean_lower.is_char_boundary(w_start)
                && clean_lower.is_char_boundary(w_end)
            {
                let window = &clean_lower[w_start..w_end];
                if let Some(iso) = extract_iso_date(window) {
                    found.push((iso, w_start, w_end));
                    idx += 3;
                    continue;
                }
            }
        }
        idx += 1;
    }
    found
}

fn classify_date_in_clause(
    clean_lower: &str,
    slice_start: usize,
    date_start: usize,
    date_end: usize,
) -> Option<ClauseDateKind> {
    if slice_start > date_start
        || date_start >= date_end
        || date_end > clean_lower.len()
        || !clean_lower.is_char_boundary(slice_start)
        || !clean_lower.is_char_boundary(date_start)
        || !clean_lower.is_char_boundary(date_end)
    {
        return None;
    }
    let before = &clean_lower[slice_start..date_start];
    let mut best: Option<(usize, ClauseDateKind)> = None;

    for (kw, kind) in [
        ("deprecating", ClauseDateKind::Deprecation),
        ("deprecation", ClauseDateKind::Deprecation),
        ("deprecated", ClauseDateKind::Deprecation),
        ("will be retired", ClauseDateKind::Retirement),
        ("scheduled for retirement", ClauseDateKind::Retirement),
        ("to be retired", ClauseDateKind::Retirement),
        ("retirement", ClauseDateKind::Retirement),
        ("retired", ClauseDateKind::Retirement),
        ("will be sunset", ClauseDateKind::Retirement),
        ("scheduled for sunset", ClauseDateKind::Retirement),
        ("sunsetted", ClauseDateKind::Retirement),
        ("sunset", ClauseDateKind::Retirement),
        ("discontinued", ClauseDateKind::Retirement),
        ("decommissioned", ClauseDateKind::Retirement),
        ("shut down", ClauseDateKind::Retirement),
        ("shutdown", ClauseDateKind::Retirement),
        ("end of life", ClauseDateKind::Retirement),
        ("end-of-life", ClauseDateKind::Retirement),
        ("announced", ClauseDateKind::NonLifecycle),
        ("published", ClauseDateKind::NonLifecycle),
        ("released", ClauseDateKind::NonLifecycle),
        ("updated", ClauseDateKind::NonLifecycle),
        ("effective", ClauseDateKind::NonLifecycle),
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = before[search_from..].find(kw) {
            let pos = search_from + rel;
            let bytes = before.as_bytes();
            let left_ok = pos == 0
                || !(bytes[pos - 1].is_ascii_alphanumeric()
                    || bytes[pos - 1] == b'-'
                    || bytes[pos - 1] == b'_');
            let right = pos + kw.len();
            let right_ok = right == bytes.len()
                || !(bytes[right].is_ascii_alphanumeric()
                    || bytes[right] == b'-'
                    || bytes[right] == b'_');
            if left_ok && right_ok {
                let end_pos = pos + kw.len();
                let replace = best.is_none_or(|(prev_end, _)| end_pos > prev_end);
                if replace {
                    best = Some((end_pos, kind));
                }
            }
            search_from = pos + 1;
            while search_from < before.len() && !before.is_char_boundary(search_from) {
                search_from += 1;
            }
        }
    }

    if let Some((_, kind)) = best {
        return Some(kind);
    }

    let after_end = find_char_boundary_up_to(clean_lower, date_end + 24);
    let after = &clean_lower[date_end..after_end];
    if ["retirement", "sunset"]
        .iter()
        .any(|kw| contains_phrase(after, kw))
    {
        return Some(ClauseDateKind::Retirement);
    }
    if contains_phrase(after, "deprecation") {
        return Some(ClauseDateKind::Deprecation);
    }
    None
}

fn extract_clause_retirement<'a>(
    sentence: &'a str,
    clause: &str,
    needle: &str,
    retrieved_date: Option<&str>,
) -> Option<(&'a str, ObservedLifecycle, Option<String>, String)> {
    let clean_lower = clause.replace(['*', '`'], "").to_ascii_lowercase();
    if !contains_phrase(&clean_lower, needle) {
        return None;
    }

    let static_exclusions = [
        "not retired",
        "not yet retired",
        "never retired",
        "not been retired",
        "remains active",
        "still active",
        "remains available",
        "still available",
        "remains supported",
        "still supported",
        "unaffected",
    ];
    let prefix_exclusions = [
        format!("except {needle}"),
        format!("excluding {needle}"),
        format!("other than {needle}"),
    ];
    if static_exclusions
        .iter()
        .any(|kw| contains_phrase(&clean_lower, kw))
        || prefix_exclusions
            .iter()
            .any(|kw| contains_phrase(&clean_lower, kw))
    {
        return None;
    }

    let lifecycle = detect_explicit_lifecycle(&clean_lower)?;
    if !matches!(
        lifecycle,
        ObservedLifecycle::Retired | ObservedLifecycle::Deprecating
    ) {
        return None;
    }
    if matches!(lifecycle, ObservedLifecycle::Deprecating)
        && !contains_phrase(&clean_lower, "retire")
        && !contains_phrase(&clean_lower, "retired")
        && !contains_phrase(&clean_lower, "sunset")
    {
        return None;
    }

    let date_spans = find_dates_with_spans(&clean_lower);
    let mut prev_date_end = 0usize;
    let mut dep_dates: Vec<String> = Vec::new();
    let mut ret_dates: Vec<String> = Vec::new();

    for (iso, start, end) in date_spans {
        match classify_date_in_clause(&clean_lower, prev_date_end, start, end) {
            Some(ClauseDateKind::Deprecation) => {
                if !dep_dates.contains(&iso) {
                    dep_dates.push(iso);
                }
            }
            Some(ClauseDateKind::Retirement) => {
                if !ret_dates.contains(&iso) {
                    ret_dates.push(iso);
                }
            }
            Some(ClauseDateKind::NonLifecycle) | None => {}
        }
        prev_date_end = end;
    }

    if ret_dates.len() != 1 || dep_dates.len() > 1 {
        return None;
    }

    let sunset_date = ret_dates.pop()?;
    let deprecation_date = dep_dates.pop();

    let resolved = match lifecycle {
        ObservedLifecycle::Retired
            if retrieved_date.is_some_and(|today| sunset_date.as_str() > today) =>
        {
            ObservedLifecycle::Deprecated
        }
        ObservedLifecycle::Deprecating
            if retrieved_date.is_some_and(|today| sunset_date.as_str() <= today) =>
        {
            ObservedLifecycle::Retired
        }
        other => other,
    };

    Some((sentence, resolved, deprecation_date, sunset_date))
}

fn extract_sentence_retirement<'a>(
    sentence: &'a str,
    needle: &str,
    retrieved_date: Option<&str>,
) -> Option<(&'a str, ObservedLifecycle, Option<String>, String)> {
    let mut matches: Vec<(&'a str, ObservedLifecycle, Option<String>, String)> = Vec::new();
    for clause in split_contrasting_clauses(sentence) {
        let clause_lower = clause.replace(['*', '`'], "").to_ascii_lowercase();
        if contains_phrase(&clause_lower, needle) {
            match extract_clause_retirement(sentence, &clause, needle, retrieved_date) {
                Some(found) => matches.push(found),
                // If a clause explicitly mentioning the model does not yield unambiguous retirement,
                // do not fall back to another clause in the same sentence.
                None => return None,
            }
        }
    }
    if matches.len() == 1 {
        matches.pop()
    } else {
        None
    }
}

fn hume_effective_url<'a>(response: &'a SourceResponse<'_>) -> &'a str {
    let trimmed = response.final_url.trim();
    if trimmed.is_empty() {
        response.requested_url
    } else {
        trimmed
    }
}

fn hume_field<T>(
    response: &SourceResponse<'_>,
    state: FieldState<T>,
    excerpt: Option<&str>,
    confidence: Confidence,
    unsupported_reason: Option<String>,
) -> ObservedField<T> {
    ObservedField {
        state,
        raw_excerpt: excerpt.map(bound_excerpt).filter(|s| !s.is_empty()),
        source_id: response.source.source_id.clone(),
        source_url: hume_effective_url(response).to_string(),
        source_kind: response.source.kind,
        retrieved_at: response.retrieved_at.to_string(),
        parser_id: response.source.parser_id.clone(),
        parser_version: response.source.parser_version.clone(),
        confidence,
        unsupported_reason,
    }
}

fn hume_empty_bundle(response: &SourceResponse<'_>) -> ModelObservationBundle {
    ModelObservationBundle {
        provider: HUME_PROVIDER_ID.to_string(),
        model_id: HUME_AUDIO_DECISIONS_ID.to_string(),
        source_id: response.source.source_id.clone(),
        source_url: hume_effective_url(response).to_string(),
        source_kind: response.source.kind,
        retrieved_at: response.retrieved_at.to_string(),
        parser_id: response.source.parser_id.clone(),
        parser_version: response.source.parser_version.clone(),
        display_name: None,
        model_family: None,
        aliases: Vec::new(),
        replacement: None,
        context_window: None,
        max_output_tokens: None,
        lifecycle_status: None,
        release_date: None,
        deprecation_date: None,
        sunset_date: None,
        modalities: None,
        capabilities: Vec::new(),
        parameters: None,
        endpoint_family: None,
        supported_endpoint_families: None,
        decision_api: None,
        pricing_dimensions: Vec::new(),
        creator_attribution: Some(hume_field(
            response,
            FieldState::Known(HumeAudioDecisionsAdapter::creator_attribution()),
            Some("Hume AI first-party Audio Decisions docs"),
            Confidence::Official,
            None,
        )),
        unsupported_fields: Vec::new(),
    }
}

fn extract_hume_overview(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let body = response.body;
    let lower = body.to_ascii_lowercase();
    if !lower.contains("audio decisions") {
        return SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset).with_warning(
            "Hume overview page did not explicitly reference Audio Decisions; failing closed",
        );
    }

    let mut bundle = hume_empty_bundle(response);
    let has_endpoint = body.contains("POST /v0/decisions/file");
    let has_api_name = body.contains("Audio Decisions API");

    if has_api_name {
        bundle.display_name = Some(hume_field(
            response,
            FieldState::Known("Hume Audio Decisions".to_string()),
            Some("Audio Decisions API"),
            Confidence::Official,
            None,
        ));
    }

    if has_endpoint {
        bundle.endpoint_family = Some(hume_field(
            response,
            FieldState::Known("decisions".to_string()),
            Some("POST /v0/decisions/file"),
            Confidence::Official,
            None,
        ));
    }

    if has_api_name && has_endpoint {
        bundle.lifecycle_status = Some(hume_field(
            response,
            FieldState::Known(ObservedLifecycle::Active),
            Some("Audio Decisions API POST /v0/decisions/file"),
            Confidence::Official,
            None,
        ));
    }

    let mut input_modalities = Vec::new();
    if lower.contains("audio") && (lower.contains("recording") || lower.contains("audio file")) {
        input_modalities.push("audio".to_string());
    }
    if lower.contains("questions")
        && (lower.contains("plain language") || lower.contains("context"))
    {
        input_modalities.push("text".to_string());
    }

    let output_modalities = if has_endpoint || lower.contains("decision model for audio") {
        vec!["decision".to_string()]
    } else {
        Vec::new()
    };

    if !input_modalities.is_empty() && !output_modalities.is_empty() {
        bundle.modalities = Some(hume_field(
            response,
            FieldState::Known(ObservedModalities {
                input: input_modalities.clone(),
                output: output_modalities,
            }),
            Some("audio, text -> decision"),
            Confidence::Official,
            None,
        ));
    }

    if has_endpoint || lower.contains("decision model") {
        bundle.capabilities.push(hume_field(
            response,
            FieldState::Known(("decisions".to_string(), true)),
            Some("Audio Decisions API"),
            Confidence::Official,
            None,
        ));
    }
    if input_modalities.iter().any(|m| m == "audio") {
        bundle.capabilities.push(hume_field(
            response,
            FieldState::Known(("audio".to_string(), true)),
            Some("Audio input"),
            Confidence::Official,
            None,
        ));
    }

    let mut primitives = Vec::new();
    for prim in ["noul", "choice", "score", "span"] {
        if contains_hume_primitive_token(&lower, prim) {
            primitives.push(prim.to_string());
        }
    }

    if has_endpoint || !primitives.is_empty() {
        let endpoints = if has_endpoint {
            vec!["POST /v0/decisions/file".to_string()]
        } else {
            Vec::new()
        };
        let availability = if lower.contains("api.cloud.hume.ai") || has_endpoint {
            Some("hosted_api".to_string())
        } else {
            None
        };
        let probabilities_supported = if lower.contains("probabilit") {
            Some(true)
        } else {
            None
        };
        bundle.decision_api = Some(hume_field(
            response,
            FieldState::Known(ObservedDecisionApi {
                native: true,
                native_name: has_api_name.then(|| "Audio Decisions API".to_string()),
                endpoints,
                availability,
                primitives,
                supported_input_modalities: (!input_modalities.is_empty())
                    .then_some(input_modalities),
                max_questions_per_request: None,
                context_window: None,
                probabilities_supported,
                confidence_semantics: None,
                base_model_lineage: None,
                notes: None,
            }),
            Some("Audio Decisions API POST /v0/decisions/file"),
            Confidence::Official,
            None,
        ));
    }

    finalize_hume_unsupported(&mut bundle);
    let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
    output.observations.push(bundle);
    output
}

fn contains_hume_primitive_token(lower: &str, prim: &str) -> bool {
    let backtick = format!("`{prim}`");
    let link = format!("primitives#{prim}");
    let json_type = format!("\"type\": \"{prim}\"");
    lower.contains(&backtick) || lower.contains(&link) || lower.contains(&json_type)
}

fn extract_hume_limits(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let body = response.body;
    let lower = body.to_ascii_lowercase();
    if !lower.contains("audio decisions") {
        return SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset).with_warning(
            "Hume limits page did not explicitly reference Audio Decisions; failing closed",
        );
    }

    let mut bundle = hume_empty_bundle(response);
    let limits_section = extract_hume_section(body, "limits")
        .or_else(|| extract_hume_section(body, "questions and context"))
        .unwrap_or_else(|| body.to_string());

    if let Some(max_q) = parse_hume_max_questions(&limits_section) {
        bundle.decision_api = Some(hume_field(
            response,
            FieldState::Known(ObservedDecisionApi {
                native: true,
                max_questions_per_request: Some(max_q),
                ..Default::default()
            }),
            Some(&format!("max_questions_per_request={max_q}")),
            Confidence::Official,
            None,
        ));
    } else {
        bundle.decision_api = Some(hume_field(
            response,
            FieldState::Unknown,
            Some("Questions limits not unambiguously stated"),
            Confidence::Official,
            Some("max_questions_per_request missing or ambiguous in limits section".to_string()),
        ));
    }

    finalize_hume_unsupported(&mut bundle);
    let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
    output.observations.push(bundle);
    output
}

fn parse_hume_max_questions(section_text: &str) -> Option<u64> {
    let norm = section_text
        .replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let lower = norm.to_ascii_lowercase();

    for pattern in ["1 to ", "up to "] {
        let mut start = 0usize;
        while let Some(rel) = lower[start..].find(pattern) {
            let after = &lower[start + rel + pattern.len()..];
            if let Some(num_tok) = after.split_whitespace().next()
                && let Ok(n) = num_tok
                    .trim_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u64>()
            {
                let rest_lower = after[num_tok.len()..].trim_start();
                if rest_lower.starts_with("per request") || rest_lower.starts_with("questions") {
                    return Some(n);
                }
            }
            start += rel + pattern.len();
        }
    }

    for marker in [
        "max questions per request",
        "max questions",
        "questions per request",
    ] {
        if let Some(idx) = lower.find(marker) {
            let after = lower[idx + marker.len()..].trim_start_matches([':', ' ']);
            if let Some(num_tok) = after.split_whitespace().next()
                && let Ok(n) = num_tok
                    .trim_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u64>()
                && n > 0
            {
                return Some(n);
            }
        }
    }
    None
}

fn extract_hume_billing(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let body = response.body;
    let lower = body.to_ascii_lowercase();
    let mut bundle = hume_empty_bundle(response);

    if !lower.contains("audio decisions") {
        bundle.pricing_dimensions.push(hume_field(
            response,
            FieldState::Unknown,
            Some("billing page missing Audio Decisions attribution"),
            Confidence::Official,
            Some(
                "billing page did not explicitly associate pricing with Audio Decisions"
                    .to_string(),
            ),
        ));
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations.push(bundle);
        return output;
    }

    let Some(pricing_section) = extract_hume_section(body, "pricing") else {
        bundle.pricing_dimensions.push(hume_field(
            response,
            FieldState::Unknown,
            Some("missing ## Pricing section"),
            Confidence::Official,
            Some("Hume billing page lacked an explicit '## Pricing' section".to_string()),
        ));
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations.push(bundle);
        return output;
    };

    let unescaped_pricing = pricing_section.replace("\\$", "$");
    let pricing_lower = unescaped_pricing.to_ascii_lowercase();
    let has_input_direction = pricing_lower.contains("input tokens")
        && (lower.contains("bills each request by its input tokens")
            || pricing_lower.contains("1m input tokens")
            || pricing_lower.contains("per 1m input tokens"));
    let has_unit_1m = pricing_lower.contains("1m input tokens");
    let has_answers_free = lower.contains("answers are not billed");

    let dollar_rates = extract_all_dollar_rates(&unescaped_pricing);
    if dollar_rates.len() != 1 || !has_input_direction || !has_unit_1m {
        let reason = if dollar_rates.is_empty() {
            "Hume ## Pricing section contained no explicit dollar rate"
        } else if dollar_rates.len() > 1 {
            "Hume ## Pricing section contained multiple unattributed dollar rates; failing closed"
        } else {
            "Hume ## Pricing section lacked unambiguous input token direction or 1M token unit"
        };
        bundle.pricing_dimensions.push(hume_field(
            response,
            FieldState::Unknown,
            Some(&unescaped_pricing),
            Confidence::Official,
            Some(reason.to_string()),
        ));
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations.push(bundle);
        return output;
    }

    let rate = dollar_rates[0];
    let Ok(denomination) = Denomination::iso_currency("USD") else {
        bundle.pricing_dimensions.push(hume_field(
            response,
            FieldState::Unknown,
            Some(&unescaped_pricing),
            Confidence::Official,
            Some("failed to construct USD denomination".to_string()),
        ));
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations.push(bundle);
        return output;
    };

    let mut condition_notes = Vec::new();
    if pricing_lower.contains("no commitment") {
        condition_notes.push("no commitment".to_string());
    }
    if pricing_lower.contains("prepaid credit") && pricing_lower.contains("invoiced") {
        condition_notes.push(
            "prepaid credit balance or invoiced (Enterprise / existing pay-as-you-go)".to_string(),
        );
    } else if pricing_lower.contains("prepaid credit") {
        condition_notes.push("prepaid credit".to_string());
    } else if pricing_lower.contains("invoiced") {
        condition_notes.push("invoiced".to_string());
    }
    if pricing_lower.contains("500,000 input tokens of free trial credit")
        && pricing_lower.contains("within 30 days")
    {
        condition_notes.push(
            "500,000 input tokens of free trial credit for new organizations in playground within 30 days"
                .to_string(),
        );
    }

    let notes = if condition_notes.is_empty() {
        None
    } else {
        Some(condition_notes.join("; "))
    };

    bundle.pricing_dimensions.push(hume_field(
        response,
        FieldState::Known(PricingDimensionObservation {
            seller_id: HUME_PROVIDER_ID.to_string(),
            seller_role: Some(SellerRole::Creator),
            route: Some("POST /v0/decisions/file".to_string()),
            operation: Some("audio_decision".to_string()),
            effective_from: None,
            effective_until: None,
            meter: BillingMeter::InputTokens,
            direction: BillingDirection::Input,
            modality: PricingModality::Decision,
            state: ComponentState::KnownPrice,
            rate: Some(rate),
            denomination: Some(denomination.clone()),
            scale: Some(BillingScale::per_million_tokens()),
            qualifiers: BillingQualifiers {
                notes,
                ..Default::default()
            },
        }),
        Some(&unescaped_pricing),
        Confidence::Official,
        None,
    ));

    if has_answers_free {
        bundle.pricing_dimensions.push(hume_field(
            response,
            FieldState::Known(PricingDimensionObservation {
                seller_id: HUME_PROVIDER_ID.to_string(),
                seller_role: Some(SellerRole::Creator),
                route: Some("POST /v0/decisions/file".to_string()),
                operation: Some("audio_decision".to_string()),
                effective_from: None,
                effective_until: None,
                meter: BillingMeter::OutputTokens,
                direction: BillingDirection::Output,
                modality: PricingModality::Decision,
                state: ComponentState::KnownFree,
                rate: Some(ExactDecimal::ZERO),
                denomination: Some(denomination),
                scale: Some(BillingScale::per_one(BillingUnitKind::Tokens)),
                qualifiers: BillingQualifiers {
                    notes: Some("Answers are not billed.".to_string()),
                    ..Default::default()
                },
            }),
            Some("Answers are not billed."),
            Confidence::Official,
            None,
        ));
    }

    finalize_hume_unsupported(&mut bundle);
    let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
    output.observations.push(bundle);
    output
}

fn finalize_hume_unsupported(bundle: &mut ModelObservationBundle) {
    let checks: &[(FieldCapability, bool, &str)] = &[
        (
            FieldCapability::DisplayName,
            bundle.display_name.is_some(),
            "display_name not present in this Hume source",
        ),
        (
            FieldCapability::ContextWindow,
            bundle.context_window.is_some(),
            "context_window not published for Hume Audio Decisions",
        ),
        (
            FieldCapability::MaxOutputTokens,
            bundle.max_output_tokens.is_some(),
            "max_output_tokens not applicable to Audio Decisions",
        ),
        (
            FieldCapability::LifecycleStatus,
            bundle.lifecycle_status.is_some(),
            "lifecycle_status not explicitly declared in this Hume source",
        ),
        (
            FieldCapability::Modalities,
            bundle.modalities.is_some(),
            "modalities not declared in this Hume source",
        ),
        (
            FieldCapability::EndpointFamily,
            bundle.endpoint_family.is_some(),
            "endpoint_family not declared in this Hume source",
        ),
        (
            FieldCapability::DecisionApi,
            bundle.decision_api.is_some(),
            "decision_api not declared in this Hume source",
        ),
        (
            FieldCapability::Pricing,
            !bundle.pricing_dimensions.is_empty(),
            "pricing not declared in this Hume source",
        ),
    ];

    for (cap, present, reason) in checks {
        if !present
            && !bundle
                .unsupported_fields
                .iter()
                .any(|(existing, _)| existing == cap)
        {
            bundle
                .unsupported_fields
                .push((*cap, (*reason).to_string()));
        }
    }
}

fn extract_hume_section(body: &str, heading_name_lower: &str) -> Option<String> {
    let mut in_section = false;
    let mut in_fence = false;
    let mut collected = Vec::new();

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence && let Some(heading) = trimmed.strip_prefix("## ") {
            if in_section {
                break;
            }
            if heading.trim().eq_ignore_ascii_case(heading_name_lower) {
                in_section = true;
            }
            continue;
        }
        if in_section && !in_fence && !trimmed.is_empty() {
            collected.push(trimmed.to_string());
        }
    }

    if in_section && !collected.is_empty() {
        Some(collected.join("\n"))
    } else {
        None
    }
}

fn extract_all_dollar_rates(text: &str) -> Vec<ExactDecimal> {
    let mut rates = Vec::new();
    for tok in text.split(|c: char| c.is_whitespace() || c == '/') {
        let cleaned =
            tok.trim_matches(|c: char| matches!(c, '*' | '_' | '`' | '(' | ')' | ',' | ';'));
        if let Some(after_dollar) = cleaned.strip_prefix('$') {
            let num = after_dollar.trim_end_matches('.');
            if !num.is_empty()
                && num.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                && let Ok(dec) = ExactDecimal::parse(num)
                && !dec.is_zero()
            {
                rates.push(dec);
            }
        }
    }
    rates
}

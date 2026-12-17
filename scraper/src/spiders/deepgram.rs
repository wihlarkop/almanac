use crate::model::ScrapedModel;
use crate::observation::{
    Confidence, CreatorAttribution, FieldState, ModelObservationBundle, ObservedField,
    PricingDimensionObservation, bound_excerpt,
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
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::{BTreeMap, HashSet};

const DEEPGRAM_PROVIDER_ID: &str = "deepgram";
const DEEPGRAM_PARSER_ID: &str = "deepgram_docs_pricing";
const DEEPGRAM_PARSER_VERSION: &str = "0.2.0";

const DOCS_URL: &str = "https://developers.deepgram.com/docs/models-languages-overview.md";
/// STT docs list Nova/Flux/etc.; the Aura (TTS) models live on a separate page.
/// Safe to crawl now that `normalize_family_ids` collapses the 100+ per-voice
/// variants down to the base family id (`aura-2`) instead of emitting each one.
const TTS_DOCS_URL: &str = "https://developers.deepgram.com/docs/tts-models.md";
const FLUX_TTS_VOICES_URL: &str = "https://developers.deepgram.com/docs/flux-tts/voices.md";
const LLMS_TXT_URL: &str = "https://developers.deepgram.com/llms.txt";
const PRICING_URL: &str = "https://deepgram.com/pricing";
const DEEPGRAM_ALLOWED_HOST: &str = "developers.deepgram.com";
const DEEPGRAM_ALLOWED_DOC_PREFIXES: &[&str] = &[
    "/docs/",
    "/speech-to-text/models-and-languages/",
    "/text-to-speech/flux-tts/",
    "/text-to-speech/aura/",
    "/llms.txt",
];

pub struct DeepgramSpider;

/// Typed `ProviderSourceAdapter` for Deepgram documentation and JSON-LD pricing offers,
/// preserving Pay-as-you-go vs Growth tiers and streaming vs pre-recorded modes instead of
/// arbitrarily promoting the first JSON-LD offer.
pub struct DeepgramPricingAdapter;

impl ProviderSourceAdapter for DeepgramPricingAdapter {
    fn adapter_id(&self) -> &str {
        "deepgram_docs_pricing"
    }

    fn provider_id(&self) -> &str {
        DEEPGRAM_PROVIDER_ID
    }

    fn sources(&self) -> Vec<SourceDescriptor> {
        let doc_source = |source_id: &str, url: &str, follow_policy| SourceDescriptor {
            source_id: source_id.to_string(),
            provider_id: DEEPGRAM_PROVIDER_ID.to_string(),
            url: url.to_string(),
            kind: SourceKind::StructuredDocs,
            declared_capabilities: vec![FieldCapability::ModelId],
            authority: SourceAuthority::FirstPartyCreator,
            parser_id: DEEPGRAM_PARSER_ID.to_string(),
            parser_version: DEEPGRAM_PARSER_VERSION.to_string(),
            allowed_hosts: vec!["developers.deepgram.com".to_string()],
            allow_redirects_within_allowed_hosts: true,
            coverage_expectation: SourceCoverageExpectation::PartialModelSubset,
            follow_policy,
            disposition: SourceDisposition::Active,
            request_headers: Vec::new(),
        };

        vec![
            doc_source("deepgram_docs_overview", DOCS_URL, FollowLinkPolicy::None),
            doc_source("deepgram_docs_tts", TTS_DOCS_URL, FollowLinkPolicy::None),
            doc_source(
                "deepgram_docs_flux_voices",
                FLUX_TTS_VOICES_URL,
                FollowLinkPolicy::None,
            ),
            doc_source(
                "deepgram_llms_txt",
                LLMS_TXT_URL,
                FollowLinkPolicy::SameOriginPathPrefix {
                    prefixes: DEEPGRAM_ALLOWED_DOC_PREFIXES
                        .iter()
                        .map(|p| (*p).to_string())
                        .collect(),
                    max_depth: 1,
                    max_follow_urls: 12,
                },
            ),
            SourceDescriptor {
                source_id: "deepgram_pricing_jsonld".to_string(),
                provider_id: DEEPGRAM_PROVIDER_ID.to_string(),
                url: PRICING_URL.to_string(),
                kind: SourceKind::JsonLdEmbedded,
                declared_capabilities: vec![FieldCapability::ModelId, FieldCapability::Pricing],
                authority: SourceAuthority::FirstPartyCreator,
                parser_id: DEEPGRAM_PARSER_ID.to_string(),
                parser_version: DEEPGRAM_PARSER_VERSION.to_string(),
                allowed_hosts: vec!["deepgram.com".to_string()],
                allow_redirects_within_allowed_hosts: true,
                coverage_expectation: SourceCoverageExpectation::PricingOnly,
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
                    "Deepgram source returned non-success HTTP status {} for {}",
                    response.status_code, response.final_url
                )),
            );
        }

        if response.final_url.contains("pricing") {
            return Ok(extract_deepgram_pricing_bundles(response));
        }

        let legacy_out = scrape_docs(&HtmlResponse {
            url: response.final_url,
            body: response.body,
        })?;
        let bundles = legacy_out
            .items
            .iter()
            .map(|item| {
                let mut bundle = ModelObservationBundle::from_legacy_scraped_model(
                    item,
                    &response.source.source_id,
                    response.retrieved_at,
                    &response.source.parser_id,
                    &response.source.parser_version,
                );
                bundle.source_kind = response.source.kind;
                bundle.creator_attribution = Some(deepgram_field(
                    response,
                    FieldState::Known(deepgram_creator_attribution(response.final_url)),
                    Some("Deepgram first-party docs"),
                    Confidence::Official,
                    None,
                ));
                bundle
            })
            .collect();
        let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
        output.observations = bundles;
        output.follow_urls = legacy_out.follow_urls;
        Ok(output)
    }
}

impl Spider for DeepgramSpider {
    fn name(&self) -> &str {
        "deepgram"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            DOCS_URL.into(),
            TTS_DOCS_URL.into(),
            FLUX_TTS_VOICES_URL.into(),
            LLMS_TXT_URL.into(),
            PRICING_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.contains("pricing") {
            scrape_pricing(res)
        } else {
            scrape_docs(res)
        }
    }
}

// ── Docs page: extract active model IDs ──────────────────────────────────────

fn is_approved_deepgram_follow_url(raw_url: &str) -> bool {
    if raw_url.contains("/llm/") {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" || parsed.host_str() != Some(DEEPGRAM_ALLOWED_HOST) {
        return false;
    }
    let path = parsed.path();
    DEEPGRAM_ALLOWED_DOC_PREFIXES
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

fn scrape_docs(res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
    let follow_urls = if res.url == LLMS_TXT_URL {
        extract_llms_txt_follow_links(
            res.body,
            res.url,
            &[
                "speech-to-text/models-and-languages",
                "models-and-languages",
                "text-to-speech/flux-tts",
                "text-to-speech/aura",
                "tts-models",
            ],
            12,
        )
        .into_iter()
        .filter(|u| is_approved_deepgram_follow_url(u))
        .collect()
    } else {
        Vec::new()
    };

    let mut models = extract_model_ids(res.body, "deepgram", res.url);
    if res.url.ends_with(".txt") || res.url.ends_with(".md") {
        models.extend(extract_markdown_models(
            res.body,
            "deepgram",
            res.url,
            &["nova-", "flux-", "base-", "enhanced-", "aura-"],
        ));
    }
    // Keep only first-party Deepgram STT/TTS model families; explicitly exclude
    // third-party hosted Whisper (`whisper-*`), language codes, and UI artifacts.
    models.retain(|m| {
        let id = m.id.trim_end_matches('.');
        !id.starts_with("whisper")
            && (id.starts_with("nova-")
                || id.starts_with("flux-")
                || id == "flux"
                || id.starts_with("base-")
                || id.starts_with("enhanced-")
                || id.starts_with("aura-"))
    });
    for m in &mut models {
        m.id = m.id.trim_end_matches('.').to_string();
    }

    // Collapse Aura voice variants to their base family id, and surface the bare
    // Flux family id — both are tracked in the catalog as bare family ids that the
    // raw extractor never produces. See `normalize_family_ids` for details.
    normalize_family_ids(&mut models);

    Ok(SpiderOutput {
        items: models,
        follow_urls,
    })
}

/// Rewrites scraped Deepgram docs ids so they match the bare *family* ids the
/// catalog tracks, then de-duplicates.
///
/// Two transforms, both designed to avoid flooding the catalog with per-variant
/// stubs:
///
/// 1. **Aura voice collapse.** Deepgram's TTS docs expose Aura models only as
///    per-voice, per-language ids — `aura-2-thalia-en` (gen-2, 100+) and the
///    unversioned `aura-asteria-en` (gen-1, 12) — but the catalog tracks just
///    the bare families `aura-2` and `aura-1`. We rewrite every voice variant
///    down to its base family (see `aura_base_family`), emitting ONLY the base
///    and never the voice variants. A bare `aura-N` passes through unchanged.
///
/// 2. **Flux TTS voice collapse.** TTS Flux voice variants (`flux-{voice}-{lang}`,
///    e.g. `flux-thalia-en`) collapse down to `flux-tts`, keeping TTS distinct from
///    STT `flux` / `flux-general-*`.
///
/// 3. **Flux STT family surfacing.** The STT catalog id is the bare `flux`, but
///    the generic extractor can never emit it: `flux` has no hyphen/dot/underscore
///    and so fails `looks_like_model_id`. Whenever the docs/pricing surface any STT
///    `flux-general-*` row (e.g. `flux-general-en`), we also emit the bare `flux`
///    family id. The `flux-general-*` ids themselves are preserved.
fn normalize_family_ids(models: &mut Vec<ScrapedModel>) {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(models.len());
    let mut has_flux_stt_variant = false;

    for mut m in models.drain(..) {
        if let Some(base) = aura_base_family(&m.id).or_else(|| flux_tts_base_family(&m.id)) {
            m.id = base.to_string();
        }
        if m.id.starts_with("flux-general-") {
            has_flux_stt_variant = true;
        }
        if seen.insert(m.id.clone()) {
            out.push(m);
        }
    }

    // Surface the bare STT Flux family id from any `flux-general-*` variant,
    // reusing a variant's source_url so the emitted stub points at a real page.
    if has_flux_stt_variant && seen.insert("flux".to_string()) {
        let source_url = out
            .iter()
            .find(|m| m.id.starts_with("flux-general-"))
            .map(|m| m.source_url.clone())
            .unwrap_or_default();
        out.push(ScrapedModel {
            id: "flux".into(),
            provider: "deepgram".into(),
            source_url,
            ..Default::default()
        });
    }

    *models = out;
}

/// Collapses TTS `flux-{voice}-{lang}` voice variants to `"flux-tts"`, leaving
/// STT `flux-general-*`, bare `"flux"`, and `"flux-tts"` untouched.
fn flux_tts_base_family(id: &str) -> Option<&'static str> {
    if id == "flux" || id == "flux-tts" || id.starts_with("flux-general-") {
        return None;
    }
    let rest = id.strip_prefix("flux-")?;
    if rest.contains('-') {
        Some("flux-tts")
    } else {
        None
    }
}

/// Returns the base Aura family id (`aura-1` / `aura-2`) for a per-voice variant
/// id, or `None` if `id` is not an Aura variant that should be collapsed (bare
/// family ids and non-Aura ids return `None`).
///
/// Two id shapes exist on the TTS docs:
/// - Gen-2 is versioned: `aura-2-thalia-en` → `aura-2`.
/// - Gen-1 (original Aura) is unversioned: `aura-asteria-en` → `aura-1`. The
///   12 gen-1 voices carry no `-1` in their id, so any `aura-<voice>-<lang>`
///   that isn't a gen-2 variant or a bare family id is gen-1.
fn aura_base_family(id: &str) -> Option<&'static str> {
    for base in ["aura-2", "aura-1"] {
        // Match `aura-2-<something>` but NOT the bare `aura-2` itself.
        if let Some(rest) = id.strip_prefix(base)
            && rest.starts_with('-')
        {
            return Some(base);
        }
    }
    // Unversioned gen-1 voice variant (e.g. `aura-asteria-en`) → `aura-1`.
    if id.starts_with("aura-") && id != "aura-1" && id != "aura-2" {
        return Some("aura-1");
    }
    None
}

// ── Pricing page: extract per-minute PAYG rates ──────────────────────────────

fn deepgram_creator_attribution(url: &str) -> CreatorAttribution {
    CreatorAttribution {
        claimed_creator: DEEPGRAM_PROVIDER_ID.to_string(),
        authority: SourceAuthority::FirstPartyCreator,
        evidence_url: url.to_string(),
        note: Some("Deepgram first-party model documentation and JSON-LD pricing.".to_string()),
    }
}

fn deepgram_field<T>(
    response: &SourceResponse<'_>,
    state: FieldState<T>,
    raw_excerpt: Option<&str>,
    confidence: Confidence,
    unsupported_reason: Option<String>,
) -> ObservedField<T> {
    ObservedField {
        state,
        raw_excerpt: raw_excerpt.map(bound_excerpt),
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

fn scrape_pricing(res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
    let html = res.body;
    // Legacy spider never guesses or promotes a single primary tier from multi-tier JSON-LD or
    // unordered HTML rows (`Pay as you go` vs `Growth`); discover model IDs only here and emit
    // full tier-qualified pricing via `DeepgramPricingAdapter`.
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for id in discover_jsonld_model_ids(html) {
        if seen.insert(id.clone()) {
            items.push(ScrapedModel {
                id,
                provider: DEEPGRAM_PROVIDER_ID.into(),
                source_url: res.url.into(),
                ..Default::default()
            });
        }
    }

    let tiers: &[(&str, &str)] = &[
        ("flux-general-en", "turn detection, natural interruption"),
        (
            "flux-general-multi",
            "multiple languages within a single conversation",
        ),
        ("nova-3-general", "highest performing model"),
    ];
    for &(id, keyword) in tiers {
        if html.contains(keyword) && seen.insert(id.to_string()) {
            items.push(ScrapedModel {
                id: id.into(),
                provider: DEEPGRAM_PROVIDER_ID.into(),
                source_url: res.url.into(),
                ..Default::default()
            });
        }
    }

    if items.iter().any(|m| m.id.starts_with("flux-general-")) && seen.insert("flux".to_string()) {
        items.push(ScrapedModel {
            id: "flux".into(),
            provider: DEEPGRAM_PROVIDER_ID.into(),
            source_url: res.url.into(),
            ..Default::default()
        });
    }

    Ok(SpiderOutput::new().items(items))
}

fn discover_jsonld_model_ids(html: &str) -> Vec<String> {
    let Ok(sel) = Selector::parse("script[type='application/ld+json']") else {
        return Vec::new();
    };
    let doc = Html::parse_document(html);
    let mut ids = Vec::new();
    for el in doc.select(&sel) {
        let raw: String = el.text().collect();
        let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim()) else {
            continue;
        };
        let mut offers = Vec::new();
        collect_jsonld_offer_values(&val, &mut offers);
        for offer in offers {
            if let Some(parsed) = parse_deepgram_offer(offer) {
                for &id in parsed.model_ids {
                    ids.push(id.to_string());
                }
            }
        }
    }
    ids
}

fn extract_deepgram_pricing_bundles(response: &SourceResponse<'_>) -> SourceExtractionOutput {
    let Ok(sel) = Selector::parse("script[type='application/ld+json']") else {
        return SourceExtractionOutput::new(SourceCoverageClaim::Unverified);
    };
    let doc = Html::parse_document(response.body);
    let parsed_docs: Vec<serde_json::Value> = doc
        .select(&sel)
        .filter_map(|el| {
            let raw: String = el.text().collect();
            serde_json::from_str::<serde_json::Value>(raw.trim()).ok()
        })
        .collect();
    let mut offers = Vec::new();
    for val in &parsed_docs {
        collect_jsonld_offer_values(val, &mut offers);
    }

    let mut grouped: BTreeMap<String, Vec<ObservedField<PricingDimensionObservation>>> =
        BTreeMap::new();
    for offer in offers {
        let Some(parsed) = parse_deepgram_offer(offer) else {
            continue;
        };
        let raw_excerpt = format!(
            "{} | tier={} | {} {} {}",
            parsed.offer_name, parsed.tier_name, parsed.price_str, "USD", parsed.unit_label
        );
        for &id in parsed.model_ids {
            let Ok(rate) = ExactDecimal::parse(&parsed.price_str) else {
                continue;
            };
            if rate.is_zero() {
                continue;
            }
            grouped
                .entry(id.to_string())
                .or_default()
                .push(deepgram_field(
                    response,
                    FieldState::Known(PricingDimensionObservation {
                        seller_id: DEEPGRAM_PROVIDER_ID.to_string(),
                        seller_role: Some(SellerRole::Creator),
                        route: None,
                        operation: Some(parsed.operation.clone()),
                        effective_from: None,
                        effective_until: None,
                        meter: parsed.meter.clone(),
                        direction: BillingDirection::Operation,
                        modality: PricingModality::Audio,
                        state: ComponentState::KnownPrice,
                        rate: Some(rate),
                        denomination: Denomination::iso_currency("USD").ok(),
                        scale: Some(parsed.scale.clone()),
                        qualifiers: BillingQualifiers {
                            tier_name: Some(parsed.tier_name.clone()),
                            notes: Some(parsed.offer_name.clone()),
                            ..Default::default()
                        },
                    }),
                    Some(&raw_excerpt),
                    Confidence::Official,
                    None,
                ));
        }
    }

    if grouped.keys().any(|k| k.starts_with("flux-general-")) {
        grouped.entry("flux".to_string()).or_default();
    }

    let observations = grouped
        .into_iter()
        .map(|(model_id, pricing_dimensions)| ModelObservationBundle {
            provider: DEEPGRAM_PROVIDER_ID.to_string(),
            model_id,
            source_id: response.source.source_id.clone(),
            source_url: response.final_url.to_string(),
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
            pricing_dimensions,
            creator_attribution: Some(deepgram_field(
                response,
                FieldState::Known(deepgram_creator_attribution(PRICING_URL)),
                Some("Deepgram first-party pricing JSON-LD"),
                Confidence::Official,
                None,
            )),
            unsupported_fields: Vec::new(),
        })
        .collect();

    let mut output = SourceExtractionOutput::new(SourceCoverageClaim::PartialOrSubset);
    output.observations = observations;
    output
}

struct ParsedDeepgramOffer {
    model_ids: &'static [&'static str],
    offer_name: String,
    tier_name: String,
    operation: String,
    meter: BillingMeter,
    scale: BillingScale,
    unit_label: &'static str,
    price_str: String,
}

fn collect_jsonld_offer_values<'a>(
    val: &'a serde_json::Value,
    out: &mut Vec<&'a serde_json::Value>,
) {
    match val {
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_jsonld_offer_values(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            if map.get("@type").and_then(|v| v.as_str()) == Some("Offer") {
                out.push(val);
            }
            for key in ["@graph", "itemListElement", "hasOfferCatalog"] {
                if let Some(child) = map.get(key) {
                    collect_jsonld_offer_values(child, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_offer_tier(offer: &serde_json::Value, offer_name: &str) -> Option<String> {
    if let Some(cat) = offer["category"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(cat.to_string());
    }
    offer_name
        .split('—')
        .nth(1)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn slugify_operation_tag(s: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    out.trim_end_matches('_').to_string()
}

fn parse_deepgram_offer(offer: &serde_json::Value) -> Option<ParsedDeepgramOffer> {
    let service_name = offer["itemOffered"]["name"].as_str()?.trim();
    // Explicitly exclude third-party hosted OpenAI Whisper Cloud offers.
    if service_name.to_ascii_lowercase().contains("whisper") {
        return None;
    }
    let currency = offer["priceCurrency"]
        .as_str()
        .or_else(|| offer["priceSpecification"]["priceCurrency"].as_str());
    if currency != Some("USD") {
        return None;
    }
    let offer_name = offer["name"].as_str()?.trim().to_string();
    // Require an explicit commercial plan/tier (e.g. `Pay as you go` or `Growth`); never promote
    // unannotated offers to standard pricing.
    let tier_name = parse_offer_tier(offer, &offer_name)?;

    let price = offer["price"]
        .as_f64()
        .or_else(|| offer["priceSpecification"]["price"].as_f64())?;
    if !price.is_finite() || price <= 0.0 {
        return None;
    }
    let unit_text = offer["priceSpecification"]["unitText"]
        .as_str()
        .unwrap_or("");

    let (model_ids, meter, scale, unit_label): (&[&'static str], BillingMeter, BillingScale, &str) =
        match (service_name, unit_text) {
            ("Flux STT English", "minute") => (
                &["flux-general-en"],
                BillingMeter::AudioMinutes,
                BillingScale::per_one(BillingUnitKind::AudioMinutes),
                "per_minute",
            ),
            ("Flux STT Multilingual", "minute") => (
                &["flux-general-multi"],
                BillingMeter::AudioMinutes,
                BillingScale::per_one(BillingUnitKind::AudioMinutes),
                "per_minute",
            ),
            ("Nova-3 Monolingual" | "Nova-3 Multilingual", "minute") => (
                &["nova-3-general", "nova-3"],
                BillingMeter::AudioMinutes,
                BillingScale::per_one(BillingUnitKind::AudioMinutes),
                "per_minute",
            ),
            ("Flux TTS", "1,000 characters") => (
                &["flux-tts"],
                BillingMeter::Characters,
                BillingScale::new(1_000, BillingUnitKind::Characters).ok()?,
                "per_1k_chars",
            ),
            ("Aura-2", "1,000 characters") => (
                &["aura-2"],
                BillingMeter::Characters,
                BillingScale::new(1_000, BillingUnitKind::Characters).ok()?,
                "per_1k_chars",
            ),
            ("Aura-1", "1,000 characters") => (
                &["aura-1"],
                BillingMeter::Characters,
                BillingScale::new(1_000, BillingUnitKind::Characters).ok()?,
                "per_1k_chars",
            ),
            _ => return None,
        };

    let mode_tag = slugify_operation_tag(&offer_name);
    let price_str = offer["price"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            offer["priceSpecification"]["price"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| price.to_string());

    Some(ParsedDeepgramOffer {
        model_ids,
        offer_name,
        tier_name,
        operation: mode_tag,
        meter,
        scale,
        unit_label,
        price_str,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(out: &SpiderOutput) -> Vec<String> {
        let mut v: Vec<String> = out.items.iter().map(|m| m.id.clone()).collect();
        v.sort();
        v
    }

    fn docs(body: &str) -> SpiderOutput {
        let res = HtmlResponse {
            url: DOCS_URL,
            body,
        };
        scrape_docs(&res).unwrap()
    }

    #[test]
    fn aura_base_family_collapses_voice_variants_only() {
        assert_eq!(aura_base_family("aura-2-thalia-en"), Some("aura-2"));
        assert_eq!(aura_base_family("aura-2-andromeda-en"), Some("aura-2"));
        assert_eq!(aura_base_family("aura-1-asteria-en"), Some("aura-1"));
        // Unversioned gen-1 voices (no `-1` in the id) collapse to aura-1.
        assert_eq!(aura_base_family("aura-asteria-en"), Some("aura-1"));
        assert_eq!(aura_base_family("aura-zeus-en"), Some("aura-1"));
        // Bare family ids are already correct and must NOT be collapsed/changed.
        assert_eq!(aura_base_family("aura-2"), None);
        assert_eq!(aura_base_family("aura-1"), None);
        // Non-Aura ids are untouched.
        assert_eq!(aura_base_family("nova-3-general"), None);
    }

    #[test]
    fn docs_collapses_aura_voice_variants_to_base_family() {
        // The TTS docs expose 100+ gen-2 plus 12 unversioned gen-1 voices; we
        // must emit ONLY the base families `aura-2`/`aura-1`, never the per-voice
        // variants (no flooding).
        let html = "<code>aura-2-thalia-en</code> <code>aura-2-andromeda-en</code> \
                    <code>aura-2-hera-en</code> <code>aura-asteria-en</code> \
                    <code>aura-zeus-en</code>";
        let out = docs(html);
        let got = ids(&out);
        // Only the two base families survive — nothing else.
        assert_eq!(got, vec!["aura-1".to_string(), "aura-2".to_string()]);
        // No per-voice variant (versioned or unversioned) should survive.
        assert!(
            !got.iter()
                .any(|id| id != "aura-1" && id != "aura-2" && id.starts_with("aura-")),
            "voice variants leaked through: {got:?}"
        );
    }

    #[test]
    fn docs_keeps_bare_aura_family_when_already_present() {
        let html = "<code>aura-2</code> <code>aura-2-thalia-en</code>";
        let out = docs(html);
        // Collapse + dedup ⇒ exactly one `aura-2`.
        assert_eq!(ids(&out), vec!["aura-2".to_string()]);
    }

    #[test]
    fn docs_surfaces_bare_flux_from_flux_variant() {
        let html = "<code>flux-general-en</code>";
        let out = docs(html);
        let got = ids(&out);
        assert!(
            got.contains(&"flux".to_string()),
            "bare flux not surfaced: {got:?}"
        );
        assert!(
            got.contains(&"flux-general-en".to_string()),
            "variant dropped: {got:?}"
        );
    }

    #[test]
    fn docs_no_flux_when_no_flux_variant() {
        let html = "<code>nova-3-general</code>";
        let out = docs(html);
        assert!(!ids(&out).contains(&"flux".to_string()));
    }

    #[test]
    fn pricing_surfaces_bare_flux_family() {
        // Minimal pricing HTML: a Flux English row with two $/min tiers.
        let html = "<div>turn detection, natural interruption</div>\
                    <span>$0.0065/min</span><span>$0.0050/min</span>";
        let res = HtmlResponse {
            url: PRICING_URL,
            body: html,
        };
        let out = scrape_pricing(&res).unwrap();
        let got = ids(&out);
        assert!(
            got.contains(&"flux".to_string()),
            "bare flux not surfaced: {got:?}"
        );
        assert!(
            got.contains(&"flux-general-en".to_string()),
            "variant dropped: {got:?}"
        );
    }
}

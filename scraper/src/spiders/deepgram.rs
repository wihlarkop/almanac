use crate::model::ScrapedModel;
use crate::pricing::all_unit_prices;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::BTreeMap;

const DOCS_URL: &str = "https://developers.deepgram.com/docs/models-languages-overview.md";
/// STT docs list Nova/Flux/etc.; the Aura (TTS) models live on a separate page.
/// Safe to crawl now that `normalize_family_ids` collapses the 100+ per-voice
/// variants down to the base family id (`aura-2`) instead of emitting each one.
const TTS_DOCS_URL: &str = "https://developers.deepgram.com/docs/tts-models.md";
const FLUX_TTS_VOICES_URL: &str = "https://developers.deepgram.com/docs/flux-tts/voices.md";
const LLMS_TXT_URL: &str = "https://developers.deepgram.com/llms.txt";
const PRICING_URL: &str = "https://deepgram.com/pricing";

/// Sanity range for Deepgram per-minute PAYG rates ($/min).
const PER_MIN_RANGE: std::ops::RangeInclusive<f64> = 0.001..=0.5;
/// Sanity range for Deepgram TTS per-1k-character rates ($/1k chars).
const PER_1K_CHARS_RANGE: std::ops::RangeInclusive<f64> = 0.001..=1.0;

pub struct DeepgramSpider;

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
        .filter(|u| !u.contains("/llm/"))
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

fn scrape_pricing(res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
    let html = res.body;
    let mut items = scrape_pricing_jsonld(html, res.url);
    if !items.is_empty() {
        if items.iter().any(|m| m.id.starts_with("flux-general-"))
            && !items.iter().any(|m| m.id == "flux")
        {
            items.push(ScrapedModel {
                id: "flux".into(),
                provider: "deepgram".into(),
                source_url: res.url.into(),
                ..Default::default()
            });
        }
        return Ok(SpiderOutput::new().items(items));
    }

    // Fallback HTML keyword/unit parser when OfferCatalog JSON-LD is absent.
    // Each tuple: (catalog_model_id, unique keyword from the tier description).
    // Deepgram lists two billing tiers ($/min) side by side per model row
    // (pay-as-you-go and growth), in an order that varies by row, so we capture
    // *all* the rates in the row and let the diff match the catalog against any
    // of them — avoiding false drift from picking the wrong column.
    let tiers: &[(&str, &str)] = &[
        // Flux English — "turn detection" appears only in the Flux English row
        ("flux-general-en", "turn detection, natural interruption"),
        // Flux Multilingual — only multilingual row has this phrase
        (
            "flux-general-multi",
            "multiple languages within a single conversation",
        ),
        // Nova-3 Monolingual — "highest performing model" is its description header
        ("nova-3-general", "highest performing model"),
    ];

    for &(id, keyword) in tiers {
        let mut rates = per_min_rates_after(html, keyword);
        if rates.is_empty() {
            continue;
        }
        let primary = rates.remove(0);
        items.push(ScrapedModel {
            id: id.into(),
            provider: "deepgram".into(),
            // per_minute rate stored in input_price for drift detection;
            // catalog.rs CatalogEntry::input_price() falls back to per_minute.
            input_price: Some(primary),
            input_price_candidates: rates,
            price_currency: Some("USD".into()),
            price_unit: Some("per_minute".into()),
            source_url: res.url.into(),
            ..Default::default()
        });
    }

    // Surface the bare `flux` family id whenever the pricing page yields any
    // Flux row. The catalog tracks `flux` as a bare family id that the generic
    // extractor can never emit (no hyphen ⇒ fails `looks_like_model_id`), so the
    // pricing page is the most reliable place to anchor it. The diff aggregates
    // scraped ids across all pages, so emitting it here clears the
    // "missing from docs" false flag without depending on docs-page content.
    if items.iter().any(|m| m.id.starts_with("flux-general-")) {
        items.push(ScrapedModel {
            id: "flux".into(),
            provider: "deepgram".into(),
            source_url: res.url.into(),
            ..Default::default()
        });
    }

    // Extract TTS per-1k-char pricing and normalize to $/1M chars.
    let tts_section = html
        .find("Text-to-Speech")
        .or_else(|| html.find("Text to Speech"))
        .map(|idx| &html[idx..])
        .unwrap_or(html);
    let tts_tiers: &[(&str, &[&str])] = &[
        ("flux-tts", &["flux-tts", "Flux TTS", "Flux"]),
        ("aura-2", &["aura-2", "Aura-2", "Aura 2"]),
        ("aura-1", &["aura-1", "Aura-1", "Aura 1"]),
    ];
    for &(id, keywords) in tts_tiers {
        let mut rates = per_million_chars_rates_after(tts_section, keywords);
        if rates.is_empty() {
            continue;
        }
        let primary = rates.remove(0);
        items.push(ScrapedModel {
            id: id.into(),
            provider: "deepgram".into(),
            input_price: Some(primary),
            input_price_candidates: rates,
            price_currency: Some("USD".into()),
            price_unit: Some("per_million_chars".into()),
            source_url: res.url.into(),
            ..Default::default()
        });
    }

    Ok(SpiderOutput::new().items(items))
}

fn scrape_pricing_jsonld(html: &str, source_url: &str) -> Vec<ScrapedModel> {
    let Ok(sel) = Selector::parse("script[type='application/ld+json']") else {
        return Vec::new();
    };
    let doc = Html::parse_document(html);
    let mut grouped: BTreeMap<(&'static str, &'static str), Vec<f64>> = BTreeMap::new();

    for el in doc.select(&sel) {
        let raw: String = el.text().collect();
        let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim()) else {
            continue;
        };
        collect_offers_from_jsonld(&val, &mut grouped);
    }

    grouped
        .into_iter()
        .filter_map(|((id, unit), mut rates)| {
            if rates.is_empty() {
                return None;
            }
            let primary = rates.remove(0);
            Some(ScrapedModel {
                id: id.into(),
                provider: "deepgram".into(),
                input_price: Some(primary),
                input_price_candidates: rates,
                price_currency: Some("USD".into()),
                price_unit: Some(unit.into()),
                source_url: source_url.into(),
                ..Default::default()
            })
        })
        .collect()
}

fn collect_offers_from_jsonld(
    val: &serde_json::Value,
    grouped: &mut BTreeMap<(&'static str, &'static str), Vec<f64>>,
) {
    match val {
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_offers_from_jsonld(item, grouped);
            }
        }
        serde_json::Value::Object(map) => {
            if map.get("@type").and_then(|v| v.as_str()) == Some("Offer") {
                record_deepgram_offer(val, grouped);
            }
            for key in ["@graph", "itemListElement", "hasOfferCatalog"] {
                if let Some(child) = map.get(key) {
                    collect_offers_from_jsonld(child, grouped);
                }
            }
        }
        _ => {}
    }
}

fn record_deepgram_offer(
    offer: &serde_json::Value,
    grouped: &mut BTreeMap<(&'static str, &'static str), Vec<f64>>,
) {
    let Some(service_name) = offer["itemOffered"]["name"].as_str() else {
        return;
    };
    // Explicitly exclude third-party hosted OpenAI Whisper Cloud offers.
    if service_name.to_ascii_lowercase().contains("whisper") {
        return;
    }
    let currency = offer["priceCurrency"]
        .as_str()
        .or_else(|| offer["priceSpecification"]["priceCurrency"].as_str());
    if currency != Some("USD") {
        return;
    }
    let Some(price) = offer["price"]
        .as_f64()
        .or_else(|| offer["priceSpecification"]["price"].as_f64())
    else {
        return;
    };
    let unit_text = offer["priceSpecification"]["unitText"]
        .as_str()
        .unwrap_or("");

    let (ids, unit, normalized_price): (&[&'static str], &'static str, f64) =
        match (service_name, unit_text) {
            ("Flux STT English", "minute") if PER_MIN_RANGE.contains(&price) => {
                (&["flux-general-en"], "per_minute", price)
            }
            ("Flux STT Multilingual", "minute") if PER_MIN_RANGE.contains(&price) => {
                (&["flux-general-multi"], "per_minute", price)
            }
            ("Nova-3 Monolingual" | "Nova-3 Multilingual", "minute")
                if PER_MIN_RANGE.contains(&price) =>
            {
                (&["nova-3-general", "nova-3"], "per_minute", price)
            }
            ("Flux TTS", "1,000 characters") if PER_1K_CHARS_RANGE.contains(&price) => {
                let per_m = (price * 1000.0 * 100.0).round() / 100.0;
                (&["flux-tts"], "per_million_chars", per_m)
            }
            ("Aura-2", "1,000 characters") if PER_1K_CHARS_RANGE.contains(&price) => {
                let per_m = (price * 1000.0 * 100.0).round() / 100.0;
                (&["aura-2"], "per_million_chars", per_m)
            }
            ("Aura-1", "1,000 characters") if PER_1K_CHARS_RANGE.contains(&price) => {
                let per_m = (price * 1000.0 * 100.0).round() / 100.0;
                (&["aura-1"], "per_million_chars", per_m)
            }
            _ => return,
        };

    for &id in ids {
        let entry = grouped.entry((id, unit)).or_default();
        if !entry
            .iter()
            .any(|existing| (*existing - normalized_price).abs() < 1e-9)
        {
            entry.push(normalized_price);
        }
    }
}

/// Number of $/min tiers Deepgram lists per model row (pay-as-you-go + growth).
const TIERS_PER_ROW: usize = 2;

/// Collects the per-minute rates listed for the model whose description contains
/// `keyword`. Each row shows exactly [`TIERS_PER_ROW`] tiers; we scan a window
/// large enough to include both (the second sits ~450 raw chars in) and take
/// only the first two, so the following row's rates can never bleed in.
fn per_min_rates_after(html: &str, keyword: &str) -> Vec<f64> {
    let Some(offset) = html.find(keyword) else {
        return Vec::new();
    };
    let mut end = (offset + 700).min(html.len());
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    all_unit_prices(&html[offset..end], "/min", &PER_MIN_RANGE)
        .into_iter()
        .take(TIERS_PER_ROW)
        .collect()
}

/// Collects TTS `/1k chars` rates after the first matching keyword and converts them
/// to USD per 1M characters (`rate * 1000`).
fn per_million_chars_rates_after(html: &str, keywords: &[&str]) -> Vec<f64> {
    let Some(offset) = keywords.iter().filter_map(|kw| html.find(kw)).min() else {
        return Vec::new();
    };
    let mut end = (offset + 700).min(html.len());
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let window = &html[offset..end];
    let mut rates = Vec::new();
    for unit in ["/1k chars", "/1k characters", "/1,000 chars"] {
        rates = all_unit_prices(window, unit, &PER_1K_CHARS_RANGE);
        if !rates.is_empty() {
            break;
        }
    }
    rates
        .into_iter()
        .take(TIERS_PER_ROW)
        .map(|r| (r * 1000.0 * 100.0).round() / 100.0)
        .collect()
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

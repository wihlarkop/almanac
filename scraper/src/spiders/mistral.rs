use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_follow_links, extract_model_ids, looks_like_model_id};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const START_URL: &str = "https://docs.mistral.ai/getting-started/models/models_overview/";
const PRICING_URL: &str = "https://docs.mistral.ai/deployment/pricing/";
const DEPRECATIONS_URL: &str = "https://docs.mistral.ai/api/deprecations/";
const BASE: &str = "https://docs.mistral.ai";

pub struct MistralSpider;

impl Spider for MistralSpider {
    fn name(&self) -> &str {
        "mistral"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            START_URL.into(),
            PRICING_URL.into(),
            DEPRECATIONS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if is_model_detail_url(res.url) {
            return Ok(SpiderOutput::new().items(extract_model(res)));
        }

        let mut items = extract_model_ids(res.body, "mistral", res.url);
        items.retain(|m| is_canonical_mistral_id(&m.id));

        Ok(SpiderOutput {
            items,
            follow_urls: extract_links(res),
        })
    }
}

fn is_model_detail_url(url: &str) -> bool {
    let trimmed = url.trim_end_matches('/');
    if trimmed.contains("/model-cards/") {
        return true;
    }
    trimmed.contains("/models/")
        && !trimmed.ends_with("/models")
        && !trimmed.ends_with("/models_overview")
}

fn extract_model(res: &HtmlResponse<'_>) -> Vec<ScrapedModel> {
    let doc = Html::parse_document(res.body);

    // Model card pages render the canonical API model ID in a <button> element
    // (a copy-to-clipboard widget). Extract it rather than using the verbose URL slug
    // (e.g. "mistral-medium-3-5" from the button vs "mistral-medium-3-5-26-04" from the URL).
    let btn_sel = Selector::parse("button").unwrap();
    let model_id = doc
        .select(&btn_sel)
        .map(|el| el.text().collect::<String>().trim().to_string())
        .find(|t| is_canonical_mistral_id(t));

    // Fall back to the URL slug if the button isn't present in the SSR HTML.
    let id = model_id.unwrap_or_else(|| {
        res.url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string()
    });

    if id.is_empty() {
        return vec![];
    }

    let h1_sel = Selector::parse("h1").unwrap();
    let display_name = doc
        .select(&h1_sel)
        .next()
        .map(|el| el.text().collect::<String>().trim().to_string());

    vec![ScrapedModel {
        id,
        provider: "mistral".into(),
        display_name,
        source_url: res.url.to_string(),
        ..Default::default()
    }]
}

/// Returns true if `s` looks like a canonical Mistral API model ID.
/// Allows up to 5 hyphens so multi-part IDs like `voxtral-mini-transcribe-realtime-*`
/// are retained while excluding verbose prose or `-latest` aliases.
fn is_canonical_mistral_id(s: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "mistral-",
        "codestral-",
        "mixtral-",
        "pixtral-",
        "devstral-",
        "voxtral-",
        "magistral-",
        "ministral-",
        "leanstral-",
        "labs-",
        "mathstral-",
        "open-mistral-",
        "open-mixtral-",
        "ocr-",
    ];
    let hyphen_count = s.chars().filter(|&c| c == '-').count();
    looks_like_model_id(s)
        && !s.ends_with("-latest")
        && hyphen_count <= 5
        && PREFIXES.iter().any(|p| s.starts_with(p))
}

fn extract_links(res: &HtmlResponse<'_>) -> Vec<String> {
    const FOLLOW_FRAGMENTS: &[&str] = &[
        "/model-cards/",
        "/models/",
        "/deployment/pricing/",
        "/api/deprecations/",
    ];
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    for fragment in FOLLOW_FRAGMENTS {
        for url in extract_follow_links(res.body, BASE, fragment) {
            if url.starts_with(BASE) && seen.insert(url.clone()) {
                links.push(url);
            }
        }
    }
    links
}

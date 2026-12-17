use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use scraper::{Html, Selector};

const START_URL: &str = "https://ai.google.dev/gemini-api/docs/models";
const PRICING_URL: &str = "https://ai.google.dev/gemini-api/docs/pricing";
const DEPRECATIONS_URL: &str = "https://ai.google.dev/gemini-api/docs/deprecations";
const BASE: &str = "https://ai.google.dev";

pub struct GoogleSpider;

impl Spider for GoogleSpider {
    fn name(&self) -> &str {
        "google"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            START_URL.into(),
            PRICING_URL.into(),
            DEPRECATIONS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let trimmed = res.url.trim_end_matches('/');
        let is_detail = trimmed.contains("/docs/models/") && !trimmed.ends_with("/docs/models");

        if is_detail {
            let mut items = extract_model(res);
            let mut seen: std::collections::HashSet<String> =
                items.iter().map(|m| m.id.clone()).collect();
            for discovered in extract_model_ids(res.body, "google", res.url) {
                if seen.insert(discovered.id.clone()) {
                    items.push(discovered);
                }
            }
            Ok(SpiderOutput::new().items(items))
        } else {
            Ok(SpiderOutput {
                items: extract_model_ids(res.body, "google", res.url),
                follow_urls: extract_links(res),
            })
        }
    }
}

fn extract_model(res: &HtmlResponse<'_>) -> Vec<ScrapedModel> {
    let id = res
        .url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return vec![];
    }

    let doc = Html::parse_document(res.body);
    let section_sel = Selector::parse("section").unwrap();
    let b_sel = Selector::parse("b").unwrap();
    let p_sel = Selector::parse("p").unwrap();
    let h1_sel = Selector::parse("h1").unwrap();

    let mut context_window = None;
    let mut max_output_tokens = None;

    for section in doc.select(&section_sel) {
        let label = section
            .select(&b_sel)
            .next()
            .map(|b| b.text().collect::<String>().to_lowercase())
            .unwrap_or_default();
        let value = section
            .select(&p_sel)
            .nth(1)
            .map(|p| p.text().collect::<String>())
            .unwrap_or_default();

        if label.contains("input token limit") {
            context_window = parse_token_count(value.trim());
        } else if label.contains("output token limit") {
            max_output_tokens = parse_token_count(value.trim());
        }
    }

    let display_name = doc
        .select(&h1_sel)
        .next()
        .map(|el| el.text().collect::<String>().trim().to_string());

    vec![ScrapedModel {
        id,
        provider: "google".into(),
        display_name,
        context_window,
        max_output_tokens,
        input_price: None,
        input_price_candidates: Vec::new(),
        output_price: None,
        price_currency: None,
        price_unit: None,
        source_url: res.url.to_string(),
    }]
}

fn extract_links(res: &HtmlResponse<'_>) -> Vec<String> {
    let doc = Html::parse_document(res.body);
    let sel = Selector::parse("a[href]").unwrap();
    let mut seen = std::collections::HashSet::new();
    let mut links = Vec::new();

    for el in doc.select(&sel) {
        if let Some(href) = el.value().attr("href") {
            let trimmed = href.trim_end_matches('/');
            let matches_target = trimmed.contains("/gemini-api/docs/models/")
                || trimmed.contains("/gemini-api/docs/pricing")
                || trimmed.contains("/gemini-api/docs/deprecations");
            if !matches_target || href.contains('#') || trimmed.ends_with("/models") {
                continue;
            }
            let url = if href.starts_with("http") {
                if !href.starts_with(&format!("{BASE}/")) {
                    continue;
                }
                href.to_string()
            } else if href.starts_with('/') {
                format!("{BASE}{href}")
            } else {
                continue;
            };
            if seen.insert(url.clone()) {
                links.push(url);
            }
        }
    }
    links
}

fn parse_token_count(text: &str) -> Option<u64> {
    if let Ok(n) = text.replace(',', "").parse::<u64>() {
        return Some(n);
    }
    let lower = text.to_lowercase();
    if let Some(n) = lower.find('m').and_then(|pos| {
        lower[..pos]
            .split_whitespace()
            .last()
            .and_then(|s| s.replace(',', "").parse::<f64>().ok())
    }) {
        return Some((n * 1_000_000.0) as u64);
    }
    if let Some(n) = lower.find('k').and_then(|pos| {
        lower[..pos]
            .split_whitespace()
            .last()
            .and_then(|s| s.replace(',', "").parse::<f64>().ok())
    }) {
        return Some((n * 1_000.0) as u64);
    }
    None
}

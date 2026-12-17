use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::hf::extract_hf_models;

const EMBEDDINGS_MD_URL: &str = "https://docs.voyageai.com/docs/embeddings.md";
const CONTEXTUALIZED_MD_URL: &str =
    "https://docs.voyageai.com/docs/contextualized-chunk-embeddings.md";
const MULTIMODAL_MD_URL: &str = "https://docs.voyageai.com/docs/multimodal-embeddings.md";
const RERANKER_MD_URL: &str = "https://docs.voyageai.com/docs/reranker.md";
const PRICING_MD_URL: &str = "https://docs.voyageai.com/docs/pricing.md";
const HF_MONGODB_URL: &str =
    "https://huggingface.co/api/models?author=MongoDB&search=voyage&limit=100";

pub struct VoyageAiSpider;

impl Spider for VoyageAiSpider {
    fn name(&self) -> &str {
        "voyageai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            EMBEDDINGS_MD_URL.into(),
            CONTEXTUALIZED_MD_URL.into(),
            MULTIMODAL_MD_URL.into(),
            RERANKER_MD_URL.into(),
            PRICING_MD_URL.into(),
            HF_MONGODB_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == HF_MONGODB_URL {
            return Ok(SpiderOutput::new().items(extract_hf_models(
                res.body,
                "voyageai",
                &["MongoDB/"],
                &["voyage-"],
            )?));
        }

        if res.url == PRICING_MD_URL {
            return Ok(SpiderOutput::new().items(extract_pricing_md(res.body, res.url)));
        }

        if res.url == RERANKER_MD_URL {
            return Ok(SpiderOutput::new().items(extract_reranker_md(res.body, res.url)));
        }

        if res.url == CONTEXTUALIZED_MD_URL {
            return Ok(SpiderOutput::new().items(extract_contextualized_md(res.body, res.url)));
        }

        Ok(SpiderOutput::new().items(extract_markdown_table_models(res.body, res.url)))
    }
}

fn is_voyage_model_id(id: &str) -> bool {
    (id.starts_with("voyage-") || id.starts_with("rerank-"))
        && id.bytes().any(|b| b.is_ascii_digit())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
        && !id.ends_with("-latest")
}

fn extract_backtick_ids(text: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        let candidate = after[..end].trim().to_ascii_lowercase();
        if is_voyage_model_id(&candidate) {
            ids.push(candidate);
        }
        rest = &after[end + 1..];
    }
    ids
}

fn extract_markdown_table_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        if cells.len() < 4 {
            continue;
        }
        let context_window = cells[2].replace(',', "").parse::<u64>().ok();
        for id in extract_backtick_ids(cells[1]) {
            if seen.insert(id.clone()) {
                models.push(ScrapedModel {
                    id,
                    provider: "voyageai".into(),
                    context_window,
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        }
    }

    models
}

fn extract_contextualized_md(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for id in extract_backtick_ids(body) {
        if id.starts_with("voyage-context-") && seen.insert(id.clone()) {
            models.push(ScrapedModel {
                id,
                provider: "voyageai".into(),
                context_window: Some(32_000),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }
    models
}

fn extract_reranker_md(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut pending_id: Option<String> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed == "</tr>" {
            pending_id = None;
            continue;
        }
        if pending_id.is_none() {
            for id in extract_backtick_ids(trimmed) {
                if id.starts_with("rerank-") {
                    pending_id = Some(id);
                    break;
                }
            }
        } else if let Ok(ctx) = trimmed.replace(',', "").parse::<u64>()
            && let Some(id) = pending_id.take()
            && seen.insert(id.clone())
        {
            models.push(ScrapedModel {
                id,
                provider: "voyageai".into(),
                context_window: Some(ctx),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }

    models
}

fn extract_pricing_md(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        if cells.len() < 4 {
            continue;
        }
        let ids = extract_backtick_ids(cells[1]);
        if ids.is_empty() {
            continue;
        }
        let amounts = extract_dollar_amounts(&cells[2..].join(" "));
        let per_million = match amounts.as_slice() {
            [first, second, ..] if *first < 0.01 => Some(*second),
            [first, ..] => Some(*first),
            [] => None,
        };
        let Some(input_price) = per_million else {
            continue;
        };

        for id in ids {
            if seen.insert(id.clone()) {
                models.push(ScrapedModel {
                    id,
                    provider: "voyageai".into(),
                    input_price: Some(input_price),
                    price_currency: Some("USD".into()),
                    price_unit: Some("per_million_tokens".into()),
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        }
    }

    models
}

fn extract_dollar_amounts(text: &str) -> Vec<f64> {
    let mut amounts = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find('$') {
        let after = &rest[pos + 1..];
        let num: String = after
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(v) = num.parse::<f64>() {
            amounts.push(v);
        }
        rest = &after[num.len()..];
    }
    amounts
}

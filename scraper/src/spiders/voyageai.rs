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

fn parse_md_cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn is_md_separator_row(cells: &[&str]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            !c.is_empty()
                && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                && c.contains('-')
        })
}

fn parse_single_usd_price(cell: &str) -> Option<f64> {
    let cleaned = cell.replace(['*', ','], "").trim().to_string();
    if cleaned.is_empty() || matches!(cleaned.as_str(), "-" | "—" | "N/A" | "n/a") {
        return None;
    }
    let dollar_count = cleaned.matches('$').count();
    if dollar_count != 1 {
        return None;
    }
    let after = cleaned.split('$').nth(1)?;
    let num: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let tail = after[num.len()..].trim();
    if !tail.is_empty() {
        return None;
    }
    num.parse::<f64>()
        .ok()
        .filter(|&v| v.is_finite() && v > 0.0)
}

fn extract_pricing_md(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut pending_header: Option<Vec<String>> = None;
    let mut active_cols: Option<(usize, Option<usize>)> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            pending_header = None;
            active_cols = None;
            continue;
        }
        let cells = parse_md_cells(trimmed);
        if is_md_separator_row(&cells) {
            if let Some(headers) = pending_header.take()
                && headers.len() == cells.len()
            {
                let model_col = headers
                    .iter()
                    .position(|h| h == "model" || h.starts_with("model "));
                let per_million_col = headers.iter().position(|h| {
                    (h.contains("per million tokens") || h.contains("per 1m tokens"))
                        && !h.contains("free")
                        && !h.contains("pixel")
                        && !h.contains("request")
                });
                active_cols = model_col.map(|mc| (mc, per_million_col));
            } else {
                active_cols = None;
            }
            continue;
        }

        if let Some((model_col, per_million_col)) = active_cols {
            let Some(model_cell) = cells.get(model_col) else {
                continue;
            };
            let ids = extract_backtick_ids(model_cell);
            if ids.is_empty() {
                continue;
            }
            let input_price = per_million_col
                .and_then(|col| cells.get(col))
                .and_then(|cell| parse_single_usd_price(cell));

            for id in ids {
                if seen.insert(id.clone()) {
                    models.push(ScrapedModel {
                        id,
                        provider: "voyageai".into(),
                        input_price,
                        price_currency: input_price.map(|_| "USD".into()),
                        price_unit: input_price.map(|_| "per_million_tokens".into()),
                        source_url: source_url.into(),
                        ..Default::default()
                    });
                }
            }
        } else {
            pending_header = Some(
                cells
                    .into_iter()
                    .map(|c| {
                        c.trim_matches('*')
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_ascii_lowercase()
                    })
                    .collect(),
            );
        }
    }

    models
}

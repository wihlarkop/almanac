use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

const HF_URL: &str =
    "https://huggingface.co/api/models?author=sarvamai&sort=lastModified&direction=-1&limit=100";
const MODELS_URL: &str = "https://docs.sarvam.ai/api/getting-started/models.md";
const DEPRECATED_URL: &str =
    "https://docs.sarvam.ai/api/api-guides-tutorials/models/deprecated-models/llms.txt";
const PRICING_URL: &str = "https://docs.sarvam.ai/api/getting-started/pricing.md";

pub struct SarvamSpider;

impl Spider for SarvamSpider {
    fn name(&self) -> &str {
        "sarvam"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            HF_URL.into(),
            MODELS_URL.into(),
            DEPRECATED_URL.into(),
            PRICING_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == HF_URL {
            let mut models = crate::spiders::hf::extract_hf_models(
                res.body,
                "sarvam",
                &["sarvamai/"],
                &["sarvam-", "prism", "shuka-", "openhathi-"],
            )?;
            for m in &mut models {
                if m.id == "prism" {
                    m.id = "sarvam-prism".into();
                }
            }
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url == MODELS_URL {
            return Ok(SpiderOutput::new().items(extract_sarvam_models_doc(res.body, res.url)));
        }

        if res.url == DEPRECATED_URL {
            return Ok(SpiderOutput::new().items(extract_sarvam_deprecated_doc(res.body, res.url)));
        }

        Ok(SpiderOutput::new().items(extract_sarvam_pricing_doc(res.body, res.url)))
    }
}

fn push_unique(
    out: &mut Vec<ScrapedModel>,
    seen: &mut HashSet<String>,
    id: &str,
    context_window: Option<u64>,
    source_url: &str,
) {
    if seen.insert(id.to_string()) {
        out.push(ScrapedModel {
            id: id.to_string(),
            provider: "sarvam".into(),
            context_window,
            source_url: source_url.into(),
            ..Default::default()
        });
    }
}

fn extract_sarvam_models_doc(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    // Only admit first-party Sarvam models; never ingest third-party Token Factory entries.
    if body.contains("/models/saaras") {
        push_unique(&mut models, &mut seen, "saaras-v4", None, source_url);
    }
    if body.contains("/models/bulbul") {
        if body.contains("Bulbul v4 Flash") {
            push_unique(&mut models, &mut seen, "bulbul-v4-flash", None, source_url);
        }
        if body.contains("Bulbul v3") {
            push_unique(&mut models, &mut seen, "bulbul-v3", None, source_url);
        }
    }
    if body.contains("/models/mayura") {
        push_unique(&mut models, &mut seen, "mayura-v1", None, source_url);
    }
    if body.contains("/models/sarvam-translate") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-translate-v1",
            None,
            source_url,
        );
    }
    if body.contains("/models/sarvam-vision") {
        push_unique(&mut models, &mut seen, "sarvam-vision", None, source_url);
    }
    if body.contains("/token-factory/models/sarvam-105b)") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-105b",
            Some(128_000),
            source_url,
        );
    }
    if body.contains("sarvam-105b-conversations") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-105b-conversations",
            Some(32_000),
            source_url,
        );
    }
    if body.contains("/token-factory/models/sarvam-prism") {
        push_unique(
            &mut models,
            &mut seen,
            "sarvam-prism",
            Some(32_768),
            source_url,
        );
    }

    models
}

fn extract_sarvam_deprecated_doc(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    if body.contains("/models/saarika.md") {
        push_unique(&mut models, &mut seen, "saarika-v2.5", None, source_url);
    }
    if body.contains("/models/sarvam-30b.md") {
        push_unique(&mut models, &mut seen, "sarvam-30b", None, source_url);
    }
    if body.contains("/models/sarvam-m.md") {
        push_unique(&mut models, &mut seen, "sarvam-m", None, source_url);
    }

    models
}

fn extract_sarvam_pricing_doc(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut models = Vec::new();
    let mut in_sarvam_section = false;

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed == "### Sarvam Models" {
            in_sarvam_section = true;
            continue;
        }
        if in_sarvam_section && trimmed.starts_with("### ") {
            break;
        }
        if !in_sarvam_section || !trimmed.starts_with('|') {
            continue;
        }
        let Some(id) = extract_backtick_id(trimmed) else {
            continue;
        };
        if !id.starts_with("sarvam-") {
            continue;
        }
        let cells: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        if cells.len() < 5 {
            continue;
        }
        let input_price = parse_inr_amount(cells[2]);
        let output_price = parse_inr_amount(cells[4]).filter(|&p| p > 0.0);
        if input_price.is_some() {
            models.push(ScrapedModel {
                id,
                provider: "sarvam".into(),
                input_price,
                output_price,
                price_currency: Some("INR".into()),
                price_unit: Some("per_million_tokens".into()),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }

    models
}

fn extract_backtick_id(line: &str) -> Option<String> {
    let start = line.find('`')?;
    let rest = &line[start + 1..];
    let end = rest.find('`')?;
    Some(rest[..end].trim().to_ascii_lowercase())
}

fn parse_inr_amount(cell: &str) -> Option<f64> {
    let pos = cell.find('₹')?;
    let after = &cell[pos + '₹'.len_utf8()..];
    let num: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    num.parse::<f64>().ok()
}

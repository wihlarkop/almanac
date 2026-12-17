use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct InternLmSpider;

impl Spider for InternLmSpider {
    fn name(&self) -> &str {
        "internlm"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=internlm&limit=100".into(),
            "https://huggingface.co/api/models?author=OpenGVLab&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(SpiderOutput::new().items(extract_hf_models(
            res.body,
            "internlm",
            &["internlm/", "OpenGVLab/"],
            &["internlm", "internvl"],
        )?))
    }
}

fn extract_hf_models(
    body: &str,
    provider: &str,
    org_prefixes: &[&str],
    model_prefixes: &[&str],
) -> Result<Vec<ScrapedModel>> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(body)?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for entry in entries {
        let Some(raw_id) = entry["id"].as_str().or_else(|| entry["modelId"].as_str()) else {
            continue;
        };
        let Some(slug_raw) = org_prefixes.iter().find_map(|p| raw_id.strip_prefix(p)) else {
            continue;
        };
        let normalized = slug_raw.to_ascii_lowercase();
        if !model_prefixes.iter().any(|p| normalized.starts_with(p))
            || is_quant_or_packaging_variant(&normalized)
            || !is_valid_model_slug(&normalized)
        {
            continue;
        }
        if seen.insert(normalized.clone()) {
            models.push(ScrapedModel {
                id: normalized,
                provider: provider.into(),
                source_url: format!("https://huggingface.co/{raw_id}"),
                ..Default::default()
            });
        }
    }

    Ok(models)
}

fn is_quant_or_packaging_variant(id: &str) -> bool {
    [
        "-gguf",
        "-awq",
        "-gptq",
        "-exl2",
        "-mlx",
        "-fp8",
        "-bnb-4bit",
    ]
    .iter()
    .any(|suffix| id.ends_with(suffix))
}

fn is_valid_model_slug(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

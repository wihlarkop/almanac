use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct PoolsideSpider;

impl Spider for PoolsideSpider {
    fn name(&self) -> &str {
        "poolside"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=poolside&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://docs.poolside.ai/get-started/supported-models.md".into(),
            "https://docs.poolside.ai/release-notes/models.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = crate::spiders::hf::extract_hf_models(
                res.body,
                "poolside",
                &["poolside/"],
                &["laguna-"],
            )?;
            models.retain(|m| m.id != "laguna-tiny-per-element" && !m.id.ends_with(".dflash"));
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url.ends_with("supported-models.md") {
            return Ok(SpiderOutput::new().items(extract_supported_models(res.body, res.url)));
        }

        Ok(SpiderOutput::new().items(extract_release_notes_models(res.body, res.url)))
    }
}

fn extract_supported_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    const HF_PREFIX: &str = "https://huggingface.co/poolside/";
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut rest = body;
    while let Some(idx) = rest.find(HF_PREFIX) {
        let after = &rest[idx + HF_PREFIX.len()..];
        let slug_raw: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .collect();
        rest = &after[slug_raw.len()..];
        let id = slug_raw.to_ascii_lowercase();
        if !id.is_empty() && seen.insert(id.clone()) {
            let context_window = match id.as_str() {
                "laguna-s-2.1" => Some(1_000_000),
                "laguna-xs-2.1" | "laguna-m.1" => Some(256_000),
                _ => None,
            };
            models.push(ScrapedModel {
                id,
                provider: "poolside".into(),
                context_window,
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }
    models
}

fn flush_release_note(
    current: &mut Option<(String, String, Option<u64>)>,
    out: &mut Vec<ScrapedModel>,
    seen: &mut HashSet<String>,
    source_url: &str,
) {
    if let Some((id, display_name, context_window)) = current.take()
        && seen.insert(id.clone())
    {
        out.push(ScrapedModel {
            id,
            provider: "poolside".into(),
            display_name: Some(display_name),
            context_window,
            source_url: source_url.into(),
            ..Default::default()
        });
    }
}

fn extract_release_notes_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut current_id: Option<(String, String, Option<u64>)> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(title) = trimmed.strip_prefix("## ") {
            flush_release_note(&mut current_id, &mut models, &mut seen, source_url);
            let name = title.trim();
            if let Some(id) = map_poolside_heading(name) {
                current_id = Some((id, name.to_string(), None));
            }
        } else if let Some((_, _, ref mut ctx)) = current_id
            && let Some(rest) = trimmed.strip_prefix("* Context window:")
        {
            *ctx = parse_context_tokens(rest);
        }
    }
    flush_release_note(&mut current_id, &mut models, &mut seen, source_url);
    models
}

fn map_poolside_heading(name: &str) -> Option<String> {
    match name {
        "Laguna S 2.1" => Some("laguna-s-2.1".into()),
        "Laguna XS 2.1" => Some("laguna-xs-2.1".into()),
        "Laguna M.1" => Some("laguna-m.1".into()),
        "Laguna XS.2" => Some("laguna-xs.2".into()),
        "Malibu 2.2" => Some("malibu-2.2".into()),
        "Malibu 2.1" => Some("malibu-2.1".into()),
        _ => None,
    }
}

fn parse_context_tokens(text: &str) -> Option<u64> {
    let token = text.split_whitespace().next()?;
    let lower = token.to_ascii_lowercase();
    if let Some(num) = lower.strip_suffix('m') {
        return num
            .replace(',', "")
            .parse::<u64>()
            .ok()
            .map(|v| v * 1_000_000);
    }
    if let Some(num) = lower.strip_suffix('k') {
        return num.replace(',', "").parse::<u64>().ok().map(|v| v * 1_000);
    }
    lower.replace(',', "").parse::<u64>().ok()
}

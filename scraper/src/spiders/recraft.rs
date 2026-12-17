use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use std::collections::HashSet;

pub struct RecraftSpider;

fn normalize_recraft_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches('.').to_ascii_lowercase();
    let normalized = if let Some(rest) = trimmed.strip_prefix("recraftv") {
        if rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            format!("recraft-v{}", rest.replace('_', "-"))
        } else {
            return None;
        }
    } else if trimmed.starts_with("recraft-") {
        trimmed.replace('_', "-")
    } else {
        return None;
    };

    if normalized.ends_with("-latest")
        || matches!(
            normalized.as_str(),
            "recraft-ai" | "recraft-api" | "recraft-docs" | "recraft-sdk"
        )
    {
        return None;
    }

    if normalized
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
    {
        Some(normalized)
    } else {
        None
    }
}

impl Spider for RecraftSpider {
    fn name(&self) -> &str {
        "recraft"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://www.recraft.ai/docs".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "recraft", res.url) {
            if let Some(id) = normalize_recraft_id(&m.id)
                && seen.insert(id.clone())
            {
                m.id = id;
                models.push(m);
            }
        }

        for raw in res.body.split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | '<' | '>'
                )
        }) {
            let candidate = raw.trim_matches(|c: char| {
                !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.'
            });
            if let Some(id) = normalize_recraft_id(candidate)
                && seen.insert(id.clone())
            {
                models.push(ScrapedModel {
                    id,
                    provider: "recraft".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

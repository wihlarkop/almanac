use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use std::collections::HashSet;

pub struct PikaSpider;

fn is_allowed_pika_id(id: &str) -> bool {
    let valid_prefix = id.starts_with("pika-") || id.starts_with("pika/");
    if !valid_prefix || id.len() < 6 || id.len() > 80 {
        return false;
    }
    if id.ends_with("-latest") || id.ends_with('/') {
        return false;
    }
    id.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_' | '/'))
}

impl Spider for PikaSpider {
    fn name(&self) -> &str {
        "pika"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://pika.art/llms.txt".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for m in extract_model_ids(res.body, "pika", res.url) {
            if is_allowed_pika_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Plain-text / Markdown token scan for https://pika.art/llms.txt,
        // applying a strict `pika-`/`pika/` allowlist to exclude 3rd-party gateway models.
        for raw in res.body.split(|c: char| {
            c.is_whitespace() || matches!(c, '`' | '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']')
        }) {
            let candidate = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if is_allowed_pika_id(candidate) && seen.insert(candidate.to_string()) {
                models.push(ScrapedModel {
                    id: candidate.to_string(),
                    provider: "pika".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

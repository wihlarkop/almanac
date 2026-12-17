use anyhow::Result;
use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=respanai&sort=lastModified&direction=-1&limit=100";
const SPAN_02_CONCEPT_URL: &str = "https://www.respan.ai/docs/documentation/span-02/concept.md";
const SPAN_01_BLOG_URL: &str = "https://www.respan.ai/blog/introducing-span-1";
const SPAN_03_BLOG_URL: &str = "https://www.respan.ai/blog/introducing-span-3";

const RESPAN_FIRST_PARTY_IDS: &[&str] = &["span-01", "span-01-lite", "span-02", "span-03"];

pub struct RespanSpider;

impl Spider for RespanSpider {
    fn name(&self) -> &str {
        "respan"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            HF_MODELS_URL.into(),
            SPAN_02_CONCEPT_URL.into(),
            SPAN_01_BLOG_URL.into(),
            SPAN_03_BLOG_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            return Ok(
                SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                    res.body,
                    "respan",
                    &["respanai/"],
                    &["span-"],
                )?),
            );
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        let lower = res.body.to_ascii_lowercase();
        for &id in RESPAN_FIRST_PARTY_IDS {
            let matched = contains_model_token(&lower, id)
                || (id == "span-01-lite" && contains_model_token(&lower, "span-01 lite"));
            if matched && seen.insert(id.to_string()) {
                items.push(ScrapedModel {
                    id: id.into(),
                    provider: "respan".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(items))
    }
}

fn contains_model_token(lower_body: &str, id: &str) -> bool {
    let bytes = lower_body.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = lower_body[search_from..].find(id) {
        let start = search_from + rel;
        let end = start + id.len();
        let left_ok = start == 0 || !is_slug_char(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_slug_char(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        search_from = end;
    }
    false
}

fn is_slug_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
}

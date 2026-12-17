use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://kling.ai/llms.txt";

pub struct KlingSpider;

fn is_allowed_kling_id(id: &str) -> bool {
    if !looks_like_model_id(id)
        || id.ends_with("-latest")
        || id.ends_with("-guide")
        || id.ends_with("-skills")
        || matches!(id, "kling-ai" | "kling-api" | "kling-v2-new")
    {
        return false;
    }

    if let Some(rest) = id.strip_prefix("kling-v") {
        rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
    } else {
        id.starts_with("kling-video-")
            || id.starts_with("kling-image-")
            || id.starts_with("kolors-virtual-try-on-")
    }
}

impl Spider for KlingSpider {
    fn name(&self) -> &str {
        "kling"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut items = Vec::new();

        for m in extract_markdown_models(
            res.body,
            "kling",
            res.url,
            &["kling-", "kolors-virtual-try-on-"],
        ) {
            if is_allowed_kling_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }

        // Also scan inline backtick spans directly so mixed-case headings like
        // `(API ID: `kling-v3`)` or table cells retain exact canonical slugs.
        let mut rest = res.body;
        while let Some(open) = rest.find('`') {
            let after = &rest[open + 1..];
            let Some(close) = after.find('`') else {
                break;
            };
            let candidate = after[..close].trim().to_ascii_lowercase();
            rest = &after[close + 1..];
            if is_allowed_kling_id(&candidate) && seen.insert(candidate.clone()) {
                items.push(ScrapedModel {
                    id: candidate,
                    provider: "kling".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(items))
    }
}

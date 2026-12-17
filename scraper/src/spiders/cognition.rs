use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_llms_txt_follow_links, extract_markdown_models};

pub struct CognitionSpider;

impl Spider for CognitionSpider {
    fn name(&self) -> &str {
        "cognition"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.devin.ai/llms.txt".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let items = extract_markdown_models(
            res.body,
            "cognition",
            res.url,
            &["swe-grep", "swe-1", "swe-2"],
        );
        let follow_urls = if res.url.ends_with("/llms.txt") {
            let candidates = extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["fast-context", "models", "swe"],
                18,
            );
            let md_only: Vec<String> = candidates
                .iter()
                .filter(|url| url.ends_with(".md"))
                .take(6)
                .cloned()
                .collect();
            if md_only.is_empty() {
                candidates.into_iter().take(6).collect()
            } else {
                md_only
            }
        } else {
            Vec::new()
        };

        Ok(SpiderOutput { items, follow_urls })
    }
}

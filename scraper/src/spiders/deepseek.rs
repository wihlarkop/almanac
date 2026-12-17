use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_follow_links, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

const PRICING_URL: &str = "https://api-docs.deepseek.com/quick_start/pricing";
const UPDATES_URL: &str = "https://api-docs.deepseek.com/updates";
const NEWS_URL: &str = "https://api-docs.deepseek.com/news";
const BASE: &str = "https://api-docs.deepseek.com";

pub struct DeepSeekSpider;

impl Spider for DeepSeekSpider {
    fn name(&self) -> &str {
        "deepseek"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![PRICING_URL.into(), UPDATES_URL.into(), NEWS_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut items = extract_model_ids(res.body, "deepseek", res.url);
        items.retain(|m| m.id.starts_with("deepseek-") && !m.id.ends_with("-latest"));

        let mut follow_urls = Vec::new();
        if res.url.contains("/updates") || res.url.contains("/news") {
            let mut seen = HashSet::new();
            for fragment in ["/updates/", "/news/"] {
                for url in extract_follow_links(res.body, BASE, fragment) {
                    if url.starts_with(BASE) && seen.insert(url.clone()) {
                        follow_urls.push(url);
                    }
                }
            }
        }

        Ok(SpiderOutput { items, follow_urls })
    }
}

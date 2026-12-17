use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://docs.lumalabs.ai/llms.txt";
const ALLOWED_PREFIXES: &[&str] = &["ray-", "photon-", "dream-machine", "uni-"];

pub struct LumaSpider;

fn is_allowed_luma_id(id: &str) -> bool {
    ALLOWED_PREFIXES.iter().any(|p| id.starts_with(p))
        && !id.ends_with("-latest")
        && !matches!(id, "ray-api" | "photon-api" | "uni-api" | "uni-docs")
}

impl Spider for LumaSpider {
    fn name(&self) -> &str {
        "luma"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(res.body, res.url, &[".md"], 40)
                .into_iter()
                .filter(|u| u.ends_with(".md"))
                .take(12)
                .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "luma", res.url, ALLOWED_PREFIXES)
            .into_iter()
            .chain(extract_model_ids(res.body, "luma", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_luma_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

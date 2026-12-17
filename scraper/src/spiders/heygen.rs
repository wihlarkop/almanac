use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_llms_txt_follow_links, extract_markdown_models};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://developers.heygen.com/llms.txt";

const ALLOWED_PREFIXES: &[&str] = &[
    "heygen-video-",
    "heygen-avatar-",
    "heygen-voice-",
    "heygen-image-",
    "heygen-decision-",
    "avatar-",
];

pub struct HeyGenSpider;

fn is_allowed_heygen_id(id: &str) -> bool {
    ALLOWED_PREFIXES.iter().any(|p| id.starts_with(p))
        && !id.ends_with("-latest")
        && !matches!(
            id,
            "avatar-id"
                | "avatar-ids"
                | "avatar-url"
                | "avatar-urls"
                | "avatar-type"
                | "avatar-style"
                | "avatar-group"
                | "avatar-groups"
                | "avatar-list"
                | "avatar-status"
                | "avatar-details"
                | "avatar-preview"
                | "avatar-name"
        )
}

impl Spider for HeyGenSpider {
    fn name(&self) -> &str {
        "heygen"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(res.body, res.url, &["/docs/models/"], 40)
                .into_iter()
                .filter(|u| u.ends_with(".md"))
                .take(10)
                .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "heygen", res.url, ALLOWED_PREFIXES) {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_heygen_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

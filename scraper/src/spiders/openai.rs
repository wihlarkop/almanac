use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_follow_links, extract_model_ids};
use anyhow::Result;

const DEVELOPERS_MODELS_URL: &str = "https://developers.openai.com/api/docs/models";
const PLATFORM_MODELS_URL: &str = "https://platform.openai.com/docs/models";
const PLATFORM_DEPRECATIONS_URL: &str = "https://platform.openai.com/docs/deprecations";

pub struct OpenAiSpider;

impl Spider for OpenAiSpider {
    fn name(&self) -> &str {
        "openai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            DEVELOPERS_MODELS_URL.into(),
            PLATFORM_MODELS_URL.into(),
            PLATFORM_DEPRECATIONS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let items = extract_model_ids(res.body, "openai", res.url);
        let mut follow_urls = Vec::new();
        let trimmed = res.url.trim_end_matches('/');
        if trimmed == DEVELOPERS_MODELS_URL {
            follow_urls.extend(extract_follow_links(
                res.body,
                "https://developers.openai.com",
                "/api/docs/models/",
            ));
        } else if trimmed == PLATFORM_MODELS_URL {
            follow_urls.extend(extract_follow_links(
                res.body,
                "https://platform.openai.com",
                "/docs/models/",
            ));
        }
        Ok(SpiderOutput { items, follow_urls })
    }
}

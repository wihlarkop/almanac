use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct HeyGenSpider;

impl Spider for HeyGenSpider {
    fn name(&self) -> &str {
        "heygen"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.heygen.com/reference/generate-video".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "heygen", res.url);
        // HeyGen API reference pages include response field names (avatar_id,
        // voice_id, has_more, etc.) — keep only avatar model IDs.
        models.retain(|m| m.id.starts_with("avatar-"));
        Ok(SpiderOutput::new().items(models))
    }
}

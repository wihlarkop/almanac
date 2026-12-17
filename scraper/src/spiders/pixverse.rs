use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct PixVerseSpider;

impl Spider for PixVerseSpider {
    fn name(&self) -> &str {
        "pixverse"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.pixverse.ai/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "pixverse", res.url);
        models.retain(|m| m.id.starts_with("pixverse-"));
        Ok(SpiderOutput::new().items(models))
    }
}

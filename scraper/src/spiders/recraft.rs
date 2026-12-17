use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct RecraftSpider;

impl Spider for RecraftSpider {
    fn name(&self) -> &str {
        "recraft"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://www.recraft.ai/docs".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "recraft", res.url);
        models.retain(|m| m.id.starts_with("recraft-") || m.id.starts_with("recraftv"));
        Ok(SpiderOutput::new().items(models))
    }
}

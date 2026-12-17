use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct LightricksSpider;

impl Spider for LightricksSpider {
    fn name(&self) -> &str {
        "lightricks"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.ltx.video/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "lightricks", res.url);
        models.retain(|m| m.id.starts_with("ltx-"));
        Ok(SpiderOutput::new().items(models))
    }
}

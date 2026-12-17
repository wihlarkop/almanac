use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct MeshySpider;

impl Spider for MeshySpider {
    fn name(&self) -> &str {
        "meshy"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.meshy.ai/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "meshy", res.url);
        models.retain(|m| m.id.starts_with("meshy-"));
        Ok(SpiderOutput::new().items(models))
    }
}

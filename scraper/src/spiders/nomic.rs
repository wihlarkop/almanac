use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct NomicSpider;

impl Spider for NomicSpider {
    fn name(&self) -> &str {
        "nomic"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.nomic.ai/reference/endpoints/nomic-embed-text".into(),
            "https://docs.nomic.ai/reference/endpoints/nomic-embed-image".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "nomic", res.url);
        models.retain(|m| m.id.starts_with("nomic-embed-") && !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

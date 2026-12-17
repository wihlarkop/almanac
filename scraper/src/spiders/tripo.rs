use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct TripoSpider;

impl Spider for TripoSpider {
    fn name(&self) -> &str {
        "tripo"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://platform.tripo3d.ai/docs".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "tripo", res.url);
        models.retain(|m| m.id.starts_with("tripo-"));
        Ok(SpiderOutput::new().items(models))
    }
}

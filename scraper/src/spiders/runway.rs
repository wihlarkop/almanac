use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct RunwaySpider;

impl Spider for RunwaySpider {
    fn name(&self) -> &str {
        "runway"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.dev.runwayml.com/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "runway", res.url);
        models.retain(|m| {
            m.id.starts_with("gen-")
                || m.id.starts_with("gen4")
                || m.id.starts_with("aleph")
                || m.id.starts_with("act-")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

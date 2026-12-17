use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct WriterSpider;

impl Spider for WriterSpider {
    fn name(&self) -> &str {
        "writer"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://dev.writer.com/api-guides/models".into(),
            "https://writer.com/pricing/".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "writer", res.url);
        models.retain(|m| m.id.starts_with("palmyra-") && !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

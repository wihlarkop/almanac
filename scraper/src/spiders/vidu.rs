use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct ViduSpider;

impl Spider for ViduSpider {
    fn name(&self) -> &str {
        "vidu"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://platform.vidu.com/docs".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "vidu", res.url);
        models.retain(|m| m.id.starts_with("vidu-") || m.id.starts_with("viduq"));
        Ok(SpiderOutput::new().items(models))
    }
}

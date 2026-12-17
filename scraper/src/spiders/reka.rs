use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct RekaSpider;

impl Spider for RekaSpider {
    fn name(&self) -> &str {
        "reka"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.reka.ai/chat/models".into(),
            "https://docs.reka.ai/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "reka", res.url);
        models.retain(|m| m.id.starts_with("reka-") && !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

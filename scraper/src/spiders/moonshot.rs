use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct MoonshotSpider;

impl Spider for MoonshotSpider {
    fn name(&self) -> &str {
        "moonshot"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.kimi.ai/docs/models".into(),
            "https://platform.kimi.ai/docs/pricing/chat".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "moonshot", res.url);
        models.retain(|m| {
            (m.id.starts_with("kimi-") || m.id.starts_with("moonshot-"))
                && !m.id.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

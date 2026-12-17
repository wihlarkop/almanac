use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct InworldSpider;

impl Spider for InworldSpider {
    fn name(&self) -> &str {
        "inworld"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.inworld.ai".into(),
            "https://inworld.ai/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "inworld", res.url);
        models.retain(|m| m.id.starts_with("inworld-tts-"));
        Ok(SpiderOutput::new().items(models))
    }
}

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct AssemblyAiSpider;

impl Spider for AssemblyAiSpider {
    fn name(&self) -> &str {
        "assemblyai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://www.assemblyai.com/docs".into(),
            "https://www.assemblyai.com/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "assemblyai", res.url);
        // Keep only first-party AssemblyAI speech model families; exclude third-party LLM Gateway entries.
        models.retain(|m| m.id.starts_with("assemblyai-") || m.id.starts_with("universal-"));
        Ok(SpiderOutput::new().items(models))
    }
}

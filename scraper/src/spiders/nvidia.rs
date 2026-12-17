use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct NvidiaSpider;

impl Spider for NvidiaSpider {
    fn name(&self) -> &str {
        "nvidia"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.nvidia.com/nim/large-language-models/latest/supported-models.html"
                .into(),
            "https://huggingface.co/nvidia".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "nvidia", res.url);
        // Retain strictly first-party NVIDIA Nemotron and Cosmos models;
        // exclude third-party models hosted in the NIM catalog.
        models.retain(|m| {
            let lower = m.id.to_lowercase();
            lower.contains("nemotron") || lower.starts_with("cosmos")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

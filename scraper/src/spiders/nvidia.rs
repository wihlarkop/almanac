use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const NVIDIA_HF_PREFIXES: &[&str] = &[
    "nemotron",
    "llama-3.1-nemotron",
    "llama-3.3-nemotron",
    "cosmos-",
    "parakeet-",
    "canary-",
    "nv-embed",
    "vila-",
];

pub struct NvidiaSpider;

impl Spider for NvidiaSpider {
    fn name(&self) -> &str {
        "nvidia"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.nvidia.com/nim/large-language-models/reference/support-matrix".into(),
            "https://huggingface.co/api/models?author=nvidia&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "nvidia", &["nvidia/"], NVIDIA_HF_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "nvidia", res.url);
        // Retain strictly first-party NVIDIA Nemotron and Cosmos models;
        // exclude third-party models hosted in the NIM catalog.
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            (lower.contains("nemotron") || lower.starts_with("cosmos-"))
                && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const BYTEDANCE_PREFIXES: &[&str] = &[
    "seed-",
    "seed3d-",
    "seedance-",
    "seedream-",
    "doubao-",
    "dola-",
    "bagel-",
    "ui-tars-",
];

pub struct ByteDanceSpider;

impl Spider for ByteDanceSpider {
    fn name(&self) -> &str {
        "bytedance"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.volcengine.com/docs/ark/1382513?lang=zh".into(),
            "https://docs.byteplus.com/en/docs/modelark/model-pricing".into(),
            "https://huggingface.co/api/models?author=ByteDance-Seed&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(
                res.body,
                "bytedance",
                &["ByteDance-Seed/"],
                BYTEDANCE_PREFIXES,
            )?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "bytedance", res.url);
        // Keep only first-party ByteDance model families, excluding hosted third-party models
        // and JS bundle noise.
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            (BYTEDANCE_PREFIXES.iter().any(|p| lower.starts_with(p))
                || lower.starts_with("dreamina-"))
                && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

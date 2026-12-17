use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct HuggingFaceSpider;

impl Spider for HuggingFaceSpider {
    fn name(&self) -> &str {
        "huggingface"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=HuggingFaceTB&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=HuggingFaceH4&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=HuggingFaceM4&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        // Strictly admit first-party HuggingFaceTB / HuggingFaceH4 / HuggingFaceM4 models;
        // never ingest third-party Hugging Face Hub models.
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "huggingface",
                &["HuggingFaceTB/", "HuggingFaceH4/", "HuggingFaceM4/"],
                &["smollm", "smolvlm", "idefics", "zephyr"],
            )?),
        )
    }
}

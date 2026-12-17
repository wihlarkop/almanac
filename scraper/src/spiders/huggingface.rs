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
        // never ingest third-party Hugging Face Hub models or training/packaging checkpoints.
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "huggingface",
            &["HuggingFaceTB/", "HuggingFaceH4/", "HuggingFaceM4/"],
            &["smollm", "smolvlm", "idefics", "zephyr"],
        )?;
        models.retain(|m| !is_hf_training_or_config_artifact(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_hf_training_or_config_artifact(id: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "-checkpoints",
        "-intermediate-checkpoints",
        "-sft-only",
        "-sft-v0.1",
        "-gsm8k-sft",
        "-qat-baseline-q",
        "-nanotron-ckpt",
        "-app-config",
        "-synthetic",
        "-add-basics",
        "-onnx-fp16",
        "-finetuned",
        "-base",
    ];
    SUFFIXES.iter().any(|s| id.ends_with(s))
}

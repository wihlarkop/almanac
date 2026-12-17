use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const ALIBABA_HF_ORGS: &[&str] = &["Qwen/", "Wan-AI/", "Tongyi-MAI/"];
const ALIBABA_HF_PREFIXES: &[&str] = &["qwen", "qwq", "qvq", "wan", "z-image"];
const ALIBABA_DOC_PREFIXES: &[&str] = &["qwen", "qwq", "qvq", "wan", "z-image-"];

pub struct AlibabaSpider;

impl Spider for AlibabaSpider {
    fn name(&self) -> &str {
        "alibaba"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://www.alibabacloud.com/help/en/model-studio/models.md".into(),
            "https://www.alibabacloud.com/help/en/model-studio/text-generation-model.md".into(),
            "https://huggingface.co/api/models?author=Qwen&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=Wan-AI&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=Tongyi-MAI&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "alibaba", ALIBABA_HF_ORGS, ALIBABA_HF_PREFIXES)?;
            models.retain(|m| is_allowed_alibaba_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "alibaba", res.url, ALIBABA_DOC_PREFIXES)
        } else {
            extract_model_ids(res.body, "alibaba", res.url)
        };
        // Keep only first-party Alibaba/Tongyi model IDs, excluding third-party models hosted on Model Studio.
        models.retain(|m| is_allowed_alibaba_id(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_alibaba_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if !ALIBABA_HF_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return false;
    }
    if lower.ends_with("-latest") || lower.ends_with("-base") || lower.ends_with("-bench") {
        return false;
    }
    // Exclude bare family headers / non-model doc slugs.
    !matches!(
        lower.as_str(),
        "qwen3.5"
            | "qwen3.6"
            | "qwen3.7"
            | "qwen3-coder"
            | "qwen3-vl"
            | "qwen-character"
            | "qwen-doc"
            | "qwen-color"
            | "qwen-code"
    )
}

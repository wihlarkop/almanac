use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const ALIBABA_HF_ORGS: &[&str] = &["Qwen/", "Wan-AI/"];
const ALIBABA_HF_PREFIXES: &[&str] = &["qwen", "qwq", "qvq", "wan"];

pub struct AlibabaSpider;

impl Spider for AlibabaSpider {
    fn name(&self) -> &str {
        "alibaba"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://www.alibabacloud.com/help/en/model-studio/models".into(),
            "https://huggingface.co/api/models?author=Qwen&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=Wan-AI&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "alibaba", ALIBABA_HF_ORGS, ALIBABA_HF_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "alibaba", res.url);
        // Keep only first-party Alibaba/Tongyi model IDs, excluding third-party models hosted on Model Studio.
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            (lower.starts_with("qwen")
                || lower.starts_with("qwq")
                || lower.starts_with("qvq")
                || lower.starts_with("wan")
                || lower.starts_with("z-image-"))
                && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

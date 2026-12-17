use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const TENCENT_PREFIXES: &[&str] = &["hunyuan", "hy-", "hy3", "hy4"];

pub struct TencentSpider;

impl Spider for TencentSpider {
    fn name(&self) -> &str {
        "tencent"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://cloud.tencent.com/document/product/1729".into(),
            "https://cloud.tencent.com/document/product/1823/131382".into(),
            "https://huggingface.co/api/models?author=tencent&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "tencent", &["tencent/"], TENCENT_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "tencent", res.url);
        // Retain first-party Tencent Hunyuan / Hy model IDs only.
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            TENCENT_PREFIXES.iter().any(|p| lower.starts_with(p)) && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

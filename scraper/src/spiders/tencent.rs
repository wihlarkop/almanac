use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct TencentSpider;

impl Spider for TencentSpider {
    fn name(&self) -> &str {
        "tencent"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://cloud.tencent.com/document/product/1729".into(),
            "https://cloud.tencent.com/document/product/1729/131925".into(),
            "https://huggingface.co/tencent".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "tencent", res.url);
        // Retain first-party Tencent Hunyuan / Hy model IDs only.
        models.retain(|m| {
            let lower = m.id.to_lowercase();
            lower.starts_with("hunyuan")
                || lower.starts_with("hy-")
                || lower.starts_with("hy3")
                || lower.starts_with("hy4")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

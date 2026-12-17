use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct ZaiSpider;

impl Spider for ZaiSpider {
    fn name(&self) -> &str {
        "zai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.z.ai/".into(),
            "https://docs.z.ai/guides/overview/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "zai", res.url);
        // Z.ai (Zhipu) model IDs: glm-* (including glm-ocr)
        models.retain(|m| m.id.starts_with("glm-") && !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

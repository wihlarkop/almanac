use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct IdeogramSpider;

impl Spider for IdeogramSpider {
    fn name(&self) -> &str {
        "ideogram"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://developer.ideogram.ai/api-reference/api-reference/generate".into(),
            "https://developer.ideogram.ai/api-reference/api-reference/generate-v2".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "ideogram", res.url);
        // Keep only first-party Ideogram image/vector model IDs and exclude hosted partner video models.
        models.retain(|m| {
            m.id.starts_with("ideogram-")
                && !m.id.contains("kling")
                && !m.id.contains("veo")
                && !m.id.contains("runway")
                && !m.id.contains("luma")
                && !m.id.contains("sora")
                && !m.id.contains("wan")
                && !m.id.contains("seedance")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

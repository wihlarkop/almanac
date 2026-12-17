use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct StabilityAiSpider;

impl Spider for StabilityAiSpider {
    fn name(&self) -> &str {
        "stabilityai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://platform.stability.ai/docs/api-reference".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "stabilityai", res.url);
        models.retain(|m| {
            m.id.starts_with("sd3")
                || m.id.starts_with("stable-diffusion-")
                || m.id.starts_with("stable-image-")
                || m.id.starts_with("stable-audio-")
                || m.id.starts_with("stable-fast-3d")
                || m.id.starts_with("stable-point-aware-3d")
                || m.id.starts_with("stable-video-")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

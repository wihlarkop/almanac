use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct LeonardoSpider;

impl Spider for LeonardoSpider {
    fn name(&self) -> &str {
        "leonardo"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.leonardo.ai/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "leonardo", res.url);
        // Keep only first-party Leonardo model families; exclude third-party hosted models (FLUX, Kling, Veo, Wan).
        models.retain(|m| {
            let is_first_party = m.id.starts_with("phoenix-")
                || m.id.starts_with("lucid-")
                || m.id.starts_with("motion-")
                || m.id.starts_with("kino-")
                || m.id.starts_with("diffusion-")
                || m.id.starts_with("vision-")
                || m.id.starts_with("leonardo-")
                || m.id.starts_with("albedo-");
            let is_third_party = m.id.starts_with("flux")
                || m.id.starts_with("kling")
                || m.id.starts_with("veo")
                || m.id.starts_with("wan");
            is_first_party && !is_third_party
        });
        Ok(SpiderOutput::new().items(models))
    }
}

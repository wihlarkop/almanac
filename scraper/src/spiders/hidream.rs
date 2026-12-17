use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

pub struct HiDreamSpider;

impl Spider for HiDreamSpider {
    fn name(&self) -> &str {
        "hidream"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=HiDream-ai&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(SpiderOutput::new().items(extract_hf_models(
            res.body,
            "hidream",
            &["HiDream-ai/"],
            &["hidream-", "varedit", "hi-mar"],
        )?))
    }
}

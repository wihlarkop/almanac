use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct HiDreamSpider;

impl Spider for HiDreamSpider {
    fn name(&self) -> &str {
        "hidream"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://huggingface.co/HiDream-ai".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "hidream", res.url);
        models.retain(|m| {
            m.id.starts_with("hidream-")
                || m.id.starts_with("varedit")
                || m.id.starts_with("hi-mar")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

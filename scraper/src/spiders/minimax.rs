use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct MiniMaxSpider;

impl Spider for MiniMaxSpider {
    fn name(&self) -> &str {
        "minimax"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.minimax.io/docs".into(),
            "https://platform.minimax.io/docs/guides/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "minimax", res.url);
        models.retain(|m| {
            (m.id.starts_with("minimax-")
                || m.id.starts_with("speech-")
                || m.id.starts_with("music-")
                || m.id.starts_with("hailuo-")
                || m.id.starts_with("image-"))
                && !m.id.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

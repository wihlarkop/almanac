use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct XiaomiSpider;

impl Spider for XiaomiSpider {
    fn name(&self) -> &str {
        "xiaomi"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.xiaomimimo.com/docs".into(),
            "https://huggingface.co/MiMo-AI".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "xiaomi", res.url);
        // Xiaomi MiMo model IDs: mimo-*
        models.retain(|m| m.id.starts_with("mimo-") && !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

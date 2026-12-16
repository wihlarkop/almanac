use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct DeepSeekSpider;

impl Spider for DeepSeekSpider {
    fn name(&self) -> &str {
        "deepseek"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://api-docs.deepseek.com/quick_start/pricing".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(SpiderOutput::new().items(extract_model_ids(res.body, "deepseek", res.url)))
    }
}

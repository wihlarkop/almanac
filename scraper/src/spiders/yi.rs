use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::hf::extract_hf_models;

pub struct YiSpider;

impl Spider for YiSpider {
    fn name(&self) -> &str {
        "yi"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=01-ai&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_hf_models(res.body, "yi", &["01-ai/"], &["yi-"])?;
        models.retain(|m| !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

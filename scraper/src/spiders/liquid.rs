use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct LiquidSpider;

impl Spider for LiquidSpider {
    fn name(&self) -> &str {
        "liquid"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=LiquidAI&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "liquid",
                &["LiquidAI/"],
                &["d1.", "d1-", "lfm"],
            )?),
        )
    }
}

use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct RespanSpider;

impl Spider for RespanSpider {
    fn name(&self) -> &str {
        "respan"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=respanai&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "respan",
                &["respanai/"],
                &["span-"],
            )?),
        )
    }
}

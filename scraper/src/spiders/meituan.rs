use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct MeituanSpider;

impl Spider for MeituanSpider {
    fn name(&self) -> &str {
        "meituan"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=meituan-longcat&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "meituan",
                &["meituan-longcat/"],
                &["longcat-"],
            )?),
        )
    }
}

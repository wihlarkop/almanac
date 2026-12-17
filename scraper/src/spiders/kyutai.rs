use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct KyutaiSpider;

impl Spider for KyutaiSpider {
    fn name(&self) -> &str {
        "kyutai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=kyutai&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "kyutai",
                &["kyutai/"],
                &["stt-", "hibiki-", "moshi"],
            )?),
        )
    }
}

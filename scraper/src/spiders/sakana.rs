use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct SakanaSpider;

impl Spider for SakanaSpider {
    fn name(&self) -> &str {
        "sakana"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=SakanaAI&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "sakana",
                &["SakanaAI/"],
                &[
                    "evollm-",
                    "evovlm-",
                    "evosdxl-",
                    "evo-",
                    "tinyswallow-",
                    "taid-",
                ],
            )?),
        )
    }
}

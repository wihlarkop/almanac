use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct ZyphraSpider;

impl Spider for ZyphraSpider {
    fn name(&self) -> &str {
        "zyphra"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=Zyphra&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "zyphra",
                &["Zyphra/"],
                &["zamba", "zonos"],
            )?),
        )
    }
}

use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct OpenBmbSpider;

impl Spider for OpenBmbSpider {
    fn name(&self) -> &str {
        "openbmb"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=openbmb&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "openbmb",
                &["openbmb/"],
                &["minicpm"],
            )?),
        )
    }
}

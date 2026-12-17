use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct ArceeSpider;

impl Spider for ArceeSpider {
    fn name(&self) -> &str {
        "arcee"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=arcee-ai&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "arcee",
                &["arcee-ai/"],
                &["afm-", "trinity-", "virtuoso-", "caller", "maestro"],
            )?),
        )
    }
}

use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct InternLmSpider;

impl Spider for InternLmSpider {
    fn name(&self) -> &str {
        "internlm"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=internlm&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=OpenGVLab&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "internlm",
                &["internlm/", "OpenGVLab/"],
                &["internlm", "internvl"],
            )?),
        )
    }
}

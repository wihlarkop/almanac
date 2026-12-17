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
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "zyphra",
            &["Zyphra/"],
            &["zamba", "zonos"],
        )?;
        models
            .retain(|m| !m.id.ends_with("-transformers") && !m.id.ends_with("-speaker-embedding"));
        Ok(SpiderOutput::new().items(models))
    }
}

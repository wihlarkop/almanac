use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct FishAudioSpider;

impl Spider for FishAudioSpider {
    fn name(&self) -> &str {
        "fishaudio"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=fishaudio&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        Ok(
            SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                res.body,
                "fishaudio",
                &["fishaudio/"],
                &["fish-speech", "openaudio-", "s2-", "drama-"],
            )?),
        )
    }
}

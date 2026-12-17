use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct PrimeIntellectSpider;

impl Spider for PrimeIntellectSpider {
    fn name(&self) -> &str {
        "primeintellect"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=PrimeIntellect&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "primeintellect",
            &["PrimeIntellect/"],
            &["intellect-"],
        )?;
        models.retain(|m| !m.id.ends_with("-sft"));
        Ok(SpiderOutput::new().items(models))
    }
}

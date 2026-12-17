use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct InclusionAiSpider;

impl Spider for InclusionAiSpider {
    fn name(&self) -> &str {
        "inclusionai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=inclusionAI&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "inclusionai",
            &["inclusionAI/"],
            &["ling-", "ring-", "ming-"],
        )?;
        models.retain(|m| !m.id.ends_with("-latest") && !m.id.ends_with("-base"));
        Ok(SpiderOutput::new().items(models))
    }
}

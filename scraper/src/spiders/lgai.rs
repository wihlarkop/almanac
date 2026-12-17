use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct LgAiSpider;

impl Spider for LgAiSpider {
    fn name(&self) -> &str {
        "lgai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=LGAI-EXAONE&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "lgai",
            &["LGAI-EXAONE/"],
            &["exaone-", "k-exaone-"],
        )?;
        models.retain(|m| !m.id.ends_with("-latest") && !m.id.ends_with("-base"));
        Ok(SpiderOutput::new().items(models))
    }
}

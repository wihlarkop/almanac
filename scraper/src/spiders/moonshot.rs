use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

pub struct MoonshotSpider;

impl Spider for MoonshotSpider {
    fn name(&self) -> &str {
        "moonshot"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.kimi.ai/docs/models".into(),
            "https://platform.kimi.ai/docs/pricing/chat".into(),
            "https://huggingface.co/api/models?author=moonshotai&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(
                res.body,
                "moonshot",
                &["moonshotai/"],
                &["kimi-", "moonshot-"],
            )?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "moonshot", res.url);
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            (lower.starts_with("kimi-") || lower.starts_with("moonshot-"))
                && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

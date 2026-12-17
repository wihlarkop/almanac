use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct TiiSpider;

impl Spider for TiiSpider {
    fn name(&self) -> &str {
        "tii"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=tiiuae&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://huggingface.co/api/models?author=tiiuae&sort=downloads&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models =
            crate::spiders::hf::extract_hf_models(res.body, "tii", &["tiiuae/"], &["falcon"])?;
        models.retain(|m| {
            !m.id.ends_with("-pre-grpo")
                && !m.id.ends_with("-pre-dpo")
                && !m.id.ends_with("-curriculum")
                && !m.id.ends_with("-1.58bit")
                && !m.id.ends_with("-dev")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

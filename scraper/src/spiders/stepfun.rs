use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct StepFunSpider;

impl Spider for StepFunSpider {
    fn name(&self) -> &str {
        "stepfun"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.stepfun.ai/docs".into(),
            "https://platform.stepfun.com/docs/overview/concept".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "stepfun", res.url);
        models.retain(|m| {
            (m.id.starts_with("step-") || m.id.starts_with("stepaudio-"))
                && !m.id.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

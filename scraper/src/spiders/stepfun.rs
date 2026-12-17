use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const STEPFUN_PREFIXES: &[&str] = &[
    "step-",
    "stepaudio-",
    "stepvideo-",
    "step1",
    "step2",
    "step3",
];

pub struct StepFunSpider;

impl Spider for StepFunSpider {
    fn name(&self) -> &str {
        "stepfun"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.stepfun.ai/docs/en/welcome".into(),
            "https://huggingface.co/api/models?author=stepfun-ai&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "stepfun", &["stepfun-ai/"], STEPFUN_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "stepfun", res.url);
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            STEPFUN_PREFIXES.iter().any(|p| lower.starts_with(p)) && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

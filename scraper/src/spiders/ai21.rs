use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct Ai21Spider;

impl Spider for Ai21Spider {
    fn name(&self) -> &str {
        "ai21"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.ai21.com/docs/overview".into(),
            "https://docs.ai21.com/docs/jamba-foundation-models".into(),
            "https://www.ai21.com/pricing/".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "ai21", res.url);
        models.retain(|m| m.id.starts_with("jamba-") && !m.id.ends_with("-latest"));
        Ok(SpiderOutput::new().items(models))
    }
}

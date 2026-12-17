use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct BflSpider;

impl Spider for BflSpider {
    fn name(&self) -> &str {
        "bfl"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.bfl.ml/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "bfl", res.url);
        models.retain(|m| m.id.starts_with("flux-") || m.id.starts_with("flux."));
        Ok(SpiderOutput::new().items(models))
    }
}

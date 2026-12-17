use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct UpstageSpider;

impl Spider for UpstageSpider {
    fn name(&self) -> &str {
        "upstage"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://console.upstage.ai/docs/models".into(),
            "https://developers.upstage.ai/docs/apis/model-overview".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "upstage", res.url);
        models.retain(|m| {
            (m.id.starts_with("solar-")
                || m.id.starts_with("document-")
                || m.id == "information-extract")
                && !m.id.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

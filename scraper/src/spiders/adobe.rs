use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct AdobeSpider;

impl Spider for AdobeSpider {
    fn name(&self) -> &str {
        "adobe"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://developer.adobe.com/firefly-services/docs/firefly-api/guides/".into(),
            "https://developer.adobe.com/firefly-services/docs/firefly-api/api/".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "adobe", res.url);
        models.retain(|m| {
            m.id.starts_with("firefly-")
                && !m.id.starts_with("firefly-api-")
                && !m.id.ends_with("-tutorial")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

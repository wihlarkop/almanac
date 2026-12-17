use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

pub struct IbmSpider;

impl Spider for IbmSpider {
    fn name(&self) -> &str {
        "ibm"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=ibm-granite&sort=lastModified&direction=-1&limit=100".into(),
            "https://www.ibm.com/granite/docs/models/granite4-1".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "ibm", &["ibm-granite/"], &["granite-"])?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "ibm", res.url);
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            lower.starts_with("granite-") && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

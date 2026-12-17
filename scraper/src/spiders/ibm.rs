use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

pub struct IbmSpider;

impl Spider for IbmSpider {
    fn name(&self) -> &str {
        "ibm"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=ibm-granite&limit=100".into(),
            "https://huggingface.co/ibm-granite".into(),
            "https://www.ibm.com/granite/docs/models/granite4-1".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(res.body) {
            for item in items {
                if let Some(full_id) = item["id"].as_str()
                    && let Some(slug) = full_id.strip_prefix("ibm-granite/")
                {
                    let id = slug.to_ascii_lowercase();
                    if is_granite_model_id(&id)
                        && looks_like_model_id(&id)
                        && seen.insert(id.clone())
                    {
                        models.push(ScrapedModel {
                            id,
                            provider: "ibm".into(),
                            source_url: res.url.into(),
                            ..Default::default()
                        });
                    }
                }
            }
            return Ok(SpiderOutput::new().items(models));
        }

        for m in extract_model_ids(res.body, "ibm", res.url) {
            if is_granite_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_granite_model_id(id: &str) -> bool {
    id.starts_with("granite-") && !id.ends_with("-latest")
}

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

pub struct XaiSpider;

impl Spider for XaiSpider {
    fn name(&self) -> &str {
        "xai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.x.ai/docs/models".into(),
            "https://docs.x.ai/openapi.json".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = if res.url.ends_with(".json") {
            extract_openapi_models(res.body, res.url)
        } else {
            extract_model_ids(res.body, "xai", res.url)
        };
        models.retain(|m| is_xai_grok_id(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_xai_grok_id(id: &str) -> bool {
    id.starts_with("grok-") && !id.starts_with("composer-") && !id.ends_with("-latest")
}

fn extract_openapi_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return vec![];
    };
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    collect_grok_ids_from_json(&json, &mut |id| {
        if seen.insert(id.to_string()) {
            models.push(ScrapedModel {
                id: id.to_string(),
                provider: "xai".into(),
                source_url: source_url.to_string(),
                ..Default::default()
            });
        }
    });
    models
}

fn collect_grok_ids_from_json(value: &serde_json::Value, push: &mut impl FnMut(&str)) {
    match value {
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            if looks_like_model_id(trimmed) && is_xai_grok_id(trimmed) {
                push(trimmed);
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr.iter().take(500) {
                collect_grok_ids_from_json(item, push);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values() {
                collect_grok_ids_from_json(val, push);
            }
        }
        _ => {}
    }
}

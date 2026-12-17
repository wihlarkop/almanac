use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

const MODELS_URL: &str = "https://docs.grok.com/developers/models.md";
const OPENAPI_URL: &str = "https://docs.grok.com/openapi.json";
const MAY_15_RETIREMENT_URL: &str =
    "https://docs.grok.com/developers/migration/may-15-retirement.md";
const NOV_2_RETIREMENT_URL: &str =
    "https://docs.grok.com/developers/migration/imagine-image-quality-nov-2.md";

pub struct XaiSpider;

impl Spider for XaiSpider {
    fn name(&self) -> &str {
        "xai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_URL.into(),
            OPENAPI_URL.into(),
            MAY_15_RETIREMENT_URL.into(),
            NOV_2_RETIREMENT_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        let candidates = if res.url.ends_with(".json") {
            extract_openapi_models(res.body, res.url)
        } else if is_html_document(res.body) {
            extract_model_ids(res.body, "xai", res.url)
        } else {
            let mut combined = extract_markdown_models(res.body, "xai", res.url, &["grok-"]);
            combined.extend(extract_model_ids(res.body, "xai", res.url));
            combined
        };

        for m in candidates {
            if is_xai_grok_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_xai_grok_id(id: &str) -> bool {
    id.starts_with("grok-")
        && !id.starts_with("composer-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

fn extract_openapi_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return vec![];
    };
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    collect_grok_ids_from_json(&json, false, false, &mut |id| {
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

fn collect_grok_ids_from_json(
    value: &serde_json::Value,
    in_model_context: bool,
    in_prose_key: bool,
    push: &mut impl FnMut(&str),
) {
    match value {
        serde_json::Value::String(s) if !in_prose_key => {
            let trimmed = s.trim();
            if looks_like_model_id(trimmed)
                && is_xai_grok_id(trimmed)
                && (in_model_context || !trimmed.contains('.'))
            {
                push(trimmed);
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr.iter().take(500) {
                collect_grok_ids_from_json(item, in_model_context, in_prose_key, push);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, val) in map {
                let next_prose = in_prose_key
                    || matches!(
                        key.as_str(),
                        "description"
                            | "summary"
                            | "title"
                            | "externalDocs"
                            | "operationId"
                            | "url"
                            | "$ref"
                    );
                let next_model_ctx = !next_prose
                    && (in_model_context
                        || matches!(
                            key.as_str(),
                            "model"
                                | "id"
                                | "model_id"
                                | "modelId"
                                | "enum"
                                | "example"
                                | "examples"
                                | "default"
                        ));
                if in_model_context && !next_prose {
                    let trimmed_key = key.trim();
                    if looks_like_model_id(trimmed_key) && is_xai_grok_id(trimmed_key) {
                        push(trimmed_key);
                    }
                }
                collect_grok_ids_from_json(val, next_model_ctx, next_prose, push);
            }
        }
        _ => {}
    }
}

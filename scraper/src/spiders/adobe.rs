use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashSet;

const OPENAPI_URL: &str =
    "https://raw.githubusercontent.com/AdobeDocs/ffs-firefly-api/main/static/firefly-api.json";

pub struct AdobeSpider;

/// Maps an Adobe Firefly `x-model-version` header enum value (e.g. `image4_standard`,
/// `image4_ultra`, `image5`, `video1_standard`) to a canonical `firefly-*` ID.
fn map_firefly_model_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.ends_with("_custom") || trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix("image") {
        let (digits, tier) = match rest.split_once('_') {
            Some((d, "standard")) => (d, None),
            Some((d, "ultra")) => (d, Some("ultra")),
            Some(_) => return None,
            None => (rest, None),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        return Some(match tier {
            Some(t) => format!("firefly-image-{digits}-{t}"),
            None => format!("firefly-image-{digits}"),
        });
    }

    if let Some(rest) = trimmed.strip_prefix("video") {
        let digits = rest.strip_suffix("_standard").unwrap_or(rest);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        return Some(format!("firefly-video-{digits}"));
    }

    None
}

fn extract_from_openapi(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let Ok(json) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(paths) = json.get("paths").and_then(Value::as_object) else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for path_item in paths.values() {
        let Some(methods) = path_item.as_object() else {
            continue;
        };
        for op in methods.values() {
            let Some(params) = op.get("parameters").and_then(Value::as_array) else {
                continue;
            };
            for param in params {
                if param.get("name").and_then(Value::as_str) != Some("x-model-version") {
                    continue;
                }
                let Some(enums) = param
                    .get("schema")
                    .and_then(|s| s.get("enum"))
                    .and_then(Value::as_array)
                else {
                    continue;
                };
                for val in enums {
                    let Some(raw) = val.as_str() else {
                        continue;
                    };
                    if let Some(id) = map_firefly_model_version(raw)
                        && seen.insert(id.clone())
                    {
                        models.push(ScrapedModel {
                            id,
                            provider: "adobe".into(),
                            source_url: source_url.into(),
                            ..Default::default()
                        });
                    }
                }
            }
        }
    }

    models
}

impl Spider for AdobeSpider {
    fn name(&self) -> &str {
        "adobe"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![OPENAPI_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_from_openapi(res.body, res.url);
        if models.is_empty() {
            models = extract_model_ids(res.body, "adobe", res.url);
            models.retain(|m| {
                m.id.starts_with("firefly-")
                    && !m.id.starts_with("firefly-api-")
                    && !m.id.ends_with("-tutorial")
            });
        }
        Ok(SpiderOutput::new().items(models))
    }
}

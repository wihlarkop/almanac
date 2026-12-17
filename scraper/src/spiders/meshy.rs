use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids, looks_like_model_id};
use anyhow::Result;
use serde_json::Value;
use std::collections::HashSet;

pub struct MeshySpider;

fn is_allowed_meshy_id(id: &str) -> bool {
    id.starts_with("meshy-")
        && !id.ends_with("-latest")
        && !id.ends_with(".zip")
        && !matches!(
            id,
            "meshy-ai"
                | "meshy-api"
                | "meshy-docs"
                | "meshy-sdk"
                | "meshy-pagination"
                | "meshy-scopes"
                | "meshy-stream"
                | "meshy-metadata"
                | "meshy-webhook-version"
                | "meshy-mcp-server"
        )
}

fn collect_meshy_from_json(
    val: &Value,
    seen: &mut HashSet<String>,
    out: &mut Vec<ScrapedModel>,
    source_url: &str,
) {
    match val {
        Value::String(s) => {
            let id = s.trim().trim_end_matches('.').to_ascii_lowercase();
            if looks_like_model_id(&id) && is_allowed_meshy_id(&id) && seen.insert(id.clone()) {
                out.push(ScrapedModel {
                    id,
                    provider: "meshy".into(),
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_meshy_from_json(item, seen, out, source_url);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_meshy_from_json(v, seen, out, source_url);
            }
        }
        _ => {}
    }
}

impl Spider for MeshySpider {
    fn name(&self) -> &str {
        "meshy"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.meshy.ai/llms.txt".into(),
            "https://docs.meshy.ai/api/v2/models.md".into(),
            "https://docs.meshy.ai/api/deprecations.md".into(),
            "https://docs.meshy.ai/api/v2/openapi.json".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        if res.url.ends_with(".json")
            && let Ok(json) = serde_json::from_str::<Value>(res.body)
        {
            collect_meshy_from_json(&json, &mut seen, &mut models, res.url);
        }

        for mut m in extract_markdown_models(res.body, "meshy", res.url, &["meshy-"])
            .into_iter()
            .chain(extract_model_ids(res.body, "meshy", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_meshy_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

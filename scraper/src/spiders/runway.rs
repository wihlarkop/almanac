use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use serde_json::Value;
use std::collections::HashSet;

pub struct RunwaySpider;

const ALLOWED_PREFIXES: &[&str] = &["gen-", "gen3", "gen4", "aleph", "act-", "act_", "gwm1"];

fn is_third_party(id: &str) -> bool {
    const THIRD_PARTY: &[&str] = &[
        "flux",
        "kling",
        "veo",
        "luma",
        "sora",
        "wan",
        "seedance",
        "openai",
        "alibaba",
        "bytedance",
    ];
    THIRD_PARTY.iter().any(|p| id.contains(p))
}

fn normalize_runway_id(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if trimmed == "gen4.5" {
        return "gen-4.5".to_string();
    }
    if trimmed.starts_with("gen4_") || trimmed.starts_with("act_") || trimmed.starts_with("gwm1_") {
        return trimmed.replace('_', "-");
    }
    trimmed
}

fn is_allowed_runway_id(id: &str) -> bool {
    if is_third_party(id) || id.ends_with("-latest") || id.len() > 64 {
        return false;
    }
    if matches!(
        id,
        "gen-api" | "gen-docs" | "aleph-api" | "act-like" | "act-on" | "gen-1"
    ) {
        return false;
    }
    if id == "aleph2" {
        return true;
    }
    ALLOWED_PREFIXES.iter().any(|p| id.starts_with(p))
        && id.bytes().any(|b| b.is_ascii_digit())
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_')
        })
}

fn collect_runway_from_json(
    val: &Value,
    seen: &mut HashSet<String>,
    out: &mut Vec<ScrapedModel>,
    source_url: &str,
) {
    match val {
        Value::String(s) => {
            let id = normalize_runway_id(s);
            if is_allowed_runway_id(&id) && seen.insert(id.clone()) {
                out.push(ScrapedModel {
                    id,
                    provider: "runway".into(),
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_runway_from_json(item, seen, out, source_url);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_runway_from_json(v, seen, out, source_url);
            }
        }
        _ => {}
    }
}

impl Spider for RunwaySpider {
    fn name(&self) -> &str {
        "runway"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.dev.runwayml.com/llms.txt".into(),
            "https://docs.dev.runwayml.com/guides/models.md".into(),
            "https://docs.dev.runwayml.com/openapi.json".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        if res.url.ends_with(".json")
            && let Ok(json) = serde_json::from_str::<Value>(res.body)
        {
            collect_runway_from_json(&json, &mut seen, &mut models, res.url);
        }

        for mut m in extract_model_ids(res.body, "runway", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "runway",
                res.url,
                ALLOWED_PREFIXES,
            ))
        {
            m.id = normalize_runway_id(&m.id);
            if is_allowed_runway_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Catch `aleph2` and underscore-form Runway IDs (`gen4_turbo`, `act_two`, etc.)
        // in Markdown backticks/code blocks.
        if !res.url.ends_with(".json") {
            for raw in res.body.split(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | ':'
                    )
            }) {
                let candidate = normalize_runway_id(raw.trim_matches(|c: char| {
                    !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.'
                }));
                if (candidate == "aleph2"
                    || raw.contains("gen4_")
                    || raw.contains("act_")
                    || raw.contains("gwm1_"))
                    && is_allowed_runway_id(&candidate)
                    && seen.insert(candidate.clone())
                {
                    models.push(ScrapedModel {
                        id: candidate,
                        provider: "runway".into(),
                        source_url: res.url.into(),
                        ..Default::default()
                    });
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

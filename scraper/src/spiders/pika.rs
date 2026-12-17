use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

const CATALOG_APIS_URL: &str = "https://api.dev.pika.art/catalog/apis";
const DEV_LLMS_TXT_URL: &str = "https://dev.pika.art/llms.txt";
const LLMS_TXT_URL: &str = "https://pika.art/llms.txt";

pub struct PikaSpider;

fn is_third_party(id: &str) -> bool {
    const THIRD_PARTY: &[&str] = &[
        "flux",
        "kling",
        "veo",
        "luma",
        "sora",
        "wan",
        "seedance",
        "seedream",
        "openai",
        "alibaba",
        "bytedance",
    ];
    THIRD_PARTY.iter().any(|p| id.contains(p))
}

fn normalize_pika_slug(raw: &str) -> String {
    let trimmed = raw
        .trim_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_ascii_lowercase();
    if trimmed == "pika-2-5" {
        "pika-2.5".to_string()
    } else {
        trimmed
    }
}

fn is_allowed_pika_id(id: &str) -> bool {
    let valid_prefix = id.starts_with("pika-")
        || matches!(
            id,
            "pikadditions" | "pikaswaps" | "pikaffects" | "pikaframes" | "pikaformance"
        );
    if !valid_prefix || id.len() < 5 || id.len() > 80 {
        return false;
    }
    if id.ends_with("-latest") || id.ends_with('/') || is_third_party(id) {
        return false;
    }
    if matches!(
        id,
        "pika-labs" | "pika-art" | "pika-api" | "pika-docs" | "pika-sdk" | "pika-hosted"
    ) {
        return false;
    }
    id.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_'))
}

fn push_pika_candidate(
    raw: &str,
    display_name: Option<String>,
    source_url: &str,
    seen: &mut HashSet<String>,
    out: &mut Vec<ScrapedModel>,
) {
    let candidate = normalize_pika_slug(raw);
    if is_allowed_pika_id(&candidate) && seen.insert(candidate.clone()) {
        out.push(ScrapedModel {
            id: candidate,
            provider: "pika".into(),
            display_name,
            source_url: source_url.into(),
            ..Default::default()
        });
    }
}

/// Extracts first-party Pika slugs from `/apps/<slug>` and `/models/pika/<slug>/` links
/// in `pika.art/llms.txt` and `dev.pika.art/llms.txt`.
fn extract_pika_llms_links(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for line in body.lines() {
        for prefix in [
            "https://pika.art/apps/",
            "https://dev.pika.art/models/pika/",
        ] {
            let mut rest = line;
            while let Some(idx) = rest.find(prefix) {
                let after = &rest[idx + prefix.len()..];
                let end = after
                    .find(|c: char| matches!(c, '/' | ')' | ']' | ' ' | '\t' | '#'))
                    .unwrap_or(after.len());
                let slug = &after[..end];
                push_pika_candidate(slug, None, source_url, &mut seen, &mut models);
                rest = &after[end..];
            }
        }
    }

    models
}

fn extract_pika_catalog_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(apis) = json.get("apis").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for entry in apis {
        // Strictly admit entries whose catalog `vendor` field is `pika`;
        // exclude all third-party vendors hosted on Pika API Club.
        if entry.get("vendor").and_then(serde_json::Value::as_str) != Some("pika") {
            continue;
        }
        let Some(api_id) = entry.get("api_id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let mut parts = api_id.split('/');
        let Some("pika") = parts.next() else {
            continue;
        };
        let Some(segment) = parts.next() else {
            continue;
        };
        let raw_model = if segment == "pika-audio" {
            parts.next().unwrap_or(segment)
        } else {
            segment
        };
        let display_name = entry
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        push_pika_candidate(raw_model, display_name, source_url, &mut seen, &mut models);
    }
    models
}

impl Spider for PikaSpider {
    fn name(&self) -> &str {
        "pika"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            CATALOG_APIS_URL.into(),
            DEV_LLMS_TXT_URL.into(),
            LLMS_TXT_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == CATALOG_APIS_URL {
            return Ok(SpiderOutput::new().items(extract_pika_catalog_models(res.body, res.url)));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_pika_llms_links(res.body, res.url)
            .into_iter()
            .chain(extract_model_ids(res.body, "pika", res.url))
            .chain(extract_markdown_models(
                res.body,
                "pika",
                res.url,
                &["pika-"],
            ))
        {
            m.id = normalize_pika_slug(&m.id);
            if is_allowed_pika_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

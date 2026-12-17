use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

const CATALOG_APIS_URL: &str = "https://api.dev.pika.art/catalog/apis";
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

fn is_allowed_pika_id(id: &str) -> bool {
    let valid_prefix = id.starts_with("pika-")
        || matches!(
            id,
            "pikadditions" | "pikaswaps" | "pikaffects" | "pikaframes"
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
        let candidate = raw_model
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase();
        if is_allowed_pika_id(&candidate) && seen.insert(candidate.clone()) {
            let display_name = entry
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            models.push(ScrapedModel {
                id: candidate,
                provider: "pika".into(),
                display_name,
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }
    models
}

impl Spider for PikaSpider {
    fn name(&self) -> &str {
        "pika"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![CATALOG_APIS_URL.into(), LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == CATALOG_APIS_URL {
            return Ok(SpiderOutput::new().items(extract_pika_catalog_models(res.body, res.url)));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "pika", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "pika",
                res.url,
                &["pika-"],
            ))
        {
            m.id = m.id.trim_end_matches('.').to_ascii_lowercase();
            if is_allowed_pika_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

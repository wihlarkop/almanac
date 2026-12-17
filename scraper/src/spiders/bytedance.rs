use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const BYTEDANCE_PREFIXES: &[&str] = &[
    "seed-",
    "seed3d-",
    "seedance-",
    "seedream-",
    "seededit-",
    "doubao-",
    "dola-",
    "bagel-",
    "ui-tars-",
];

pub struct ByteDanceSpider;

impl Spider for ByteDanceSpider {
    fn name(&self) -> &str {
        "bytedance"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.volcengine.com/docs/ark/model-list?lang=zh".into(),
            "https://docs.byteplus.com/en/docs/modelark/model-pricing".into(),
            "https://huggingface.co/api/models?author=ByteDance-Seed&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(
                res.body,
                "bytedance",
                &["ByteDance-Seed/"],
                BYTEDANCE_PREFIXES,
            )?;
            models.retain(|m| is_allowed_bytedance_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let mut push_if_valid = |raw: &str| {
            let lower = raw.trim().to_ascii_lowercase();
            if is_allowed_bytedance_id(&lower) && seen.insert(lower.clone()) {
                models.push(ScrapedModel {
                    id: lower,
                    provider: "bytedance".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        };

        for m in extract_model_ids(res.body, "bytedance", res.url) {
            push_if_valid(&m.id);
        }
        for token in extract_embedded_doc_ids(res.body) {
            push_if_valid(&token);
        }

        Ok(SpiderOutput::new().items(models))
    }
}

/// Extracts model identifiers from Volcengine Ark `model/detail?Id=<id>` links and
/// BytePlus/Volcengine SSR inlineCode JSON fragments (`\"insert\":\"<id>\",\"attributes\":{\"inlineCode\":\"true\"}`).
fn extract_embedded_doc_ids(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for needle in ["model/detail?Id=", "\\\"insert\\\":\\\""] {
        let mut rest = body;
        while let Some(pos) = rest.find(needle) {
            let after = &rest[pos + needle.len()..];
            if needle == "model/detail?Id=" {
                let end = after
                    .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.' | '_'))
                    .unwrap_or(after.len());
                if end > 0 {
                    out.push(after[..end].to_string());
                }
                rest = &after[end..];
            } else if let Some(q_end) = after.find("\\\"") {
                let candidate = &after[..q_end];
                let tail = &after[q_end + 2..];
                if tail.starts_with(",\\\"attributes\\\":{\\\"inlineCode\\\":\\\"true\\\"}") {
                    out.push(candidate.to_string());
                }
                rest = tail;
            } else {
                break;
            }
        }
    }
    out
}

fn is_allowed_bytedance_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    let has_prefix =
        BYTEDANCE_PREFIXES.iter().any(|p| lower.starts_with(p)) || lower.starts_with("dreamina-");
    if !has_prefix || !looks_like_model_id(&lower) {
        return false;
    }
    if lower.ends_with("-latest")
        || lower.ends_with("-base")
        || lower.ends_with("-base-wosyn")
        || lower.ends_with("-api")
        || lower.ends_with("-guide")
        || lower.ends_with("-tutorial")
        || lower.ends_with("-pricing")
        || lower.ends_with("-rules")
        || lower.ends_with("-agreement")
    {
        return false;
    }
    !(lower.starts_with("doubao-assistant")
        || lower.starts_with("doubao-work")
        || lower.starts_with("doubao-trademark")
        || lower.starts_with("seed3d-studio")
        || lower.starts_with("seed3d-badcase")
        || lower.starts_with("seed-badcase")
        || lower.starts_with("seed-world"))
}

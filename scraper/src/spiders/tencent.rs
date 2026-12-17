use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const TENCENT_PREFIXES: &[&str] = &["hunyuan", "hy-", "hy3", "hy4"];

pub struct TencentSpider;

impl Spider for TencentSpider {
    fn name(&self) -> &str {
        "tencent"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://cloud.tencent.com/document/product/1729/105701".into(),
            "https://cloud.tencent.com/document/product/1729/111007".into(),
            "https://cloud.tencent.com/document/product/1823/131382".into(),
            "https://huggingface.co/api/models?author=tencent&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let disallowed = disallowed_hf_slugs(res.body);
            let mut models =
                extract_hf_models(res.body, "tencent", &["tencent/"], TENCENT_PREFIXES)?;
            models.retain(|m| is_allowed_tencent_id(&m.id) && !disallowed.contains(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let mut push_if_valid = |raw: &str| {
            let lower = raw.trim().to_ascii_lowercase();
            if is_allowed_tencent_id(&lower) && seen.insert(lower.clone()) {
                models.push(ScrapedModel {
                    id: lower,
                    provider: "tencent".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        };

        for m in extract_model_ids(res.body, "tencent", res.url) {
            push_if_valid(&m.id);
        }

        // Tencent Cloud Slate docs render inline model IDs in <span>, <p>, and <td> text.
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, td, th, li, p, span") {
            for el in doc.select(&sel) {
                let text: String = el.text().collect();
                for raw in text.split(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '"' | '\''
                                | '`'
                                | '('
                                | ')'
                                | '['
                                | ']'
                                | ','
                                | ';'
                                | ':'
                                | '：'
                                | '、'
                                | '，'
                                | '。'
                                | '/'
                        )
                }) {
                    let token = raw
                        .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                        .to_ascii_lowercase();
                    push_if_valid(&token);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_tencent_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if lower.ends_with("-latest") || lower.ends_with("-base") || lower == "hunyuan-catalog" {
        return false;
    }
    if matches!(lower.as_str(), "hy3" | "hy4") {
        return true;
    }
    TENCENT_PREFIXES.iter().any(|p| lower.starts_with(p)) && looks_like_model_id(&lower)
}

fn disallowed_hf_slugs(body: &str) -> HashSet<String> {
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(body) else {
        return HashSet::new();
    };
    let mut disallowed = HashSet::new();
    for entry in entries {
        let Some(raw_id) = entry["id"].as_str().or_else(|| entry["modelId"].as_str()) else {
            continue;
        };
        let Some(slug) = raw_id.strip_prefix("tencent/") else {
            continue;
        };
        let Some(tags) = entry["tags"].as_array() else {
            continue;
        };
        let has_third_party_base = tags.iter().filter_map(|t| t.as_str()).any(|tag| {
            let Some(rest) = tag.strip_prefix("base_model:") else {
                return false;
            };
            let base = rest.rsplit_once(':').map_or(rest, |(_, b)| b);
            !base.to_ascii_lowercase().starts_with("tencent/")
        });
        if has_third_party_base {
            disallowed.insert(slug.to_ascii_lowercase());
        }
    }
    disallowed
}

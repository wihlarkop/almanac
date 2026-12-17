use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

pub struct XiaomiSpider;

impl Spider for XiaomiSpider {
    fn name(&self) -> &str {
        "xiaomi"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://mimo.mi.com/docs/en-US/quick-start/summary/model.md".into(),
            "https://mimo.mi.com/docs/en-US/price/pay-as-you-go.md".into(),
            "https://mimo.mi.com/docs/en-US/updates/deprecate.md".into(),
            "https://huggingface.co/api/models?author=XiaomiMiMo&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let disallowed = disallowed_hf_slugs(res.body);
            let mut models = extract_hf_models(res.body, "xiaomi", &["XiaomiMiMo/"], &["mimo-"])?;
            models.retain(|m| is_allowed_xiaomi_id(&m.id) && !disallowed.contains(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "xiaomi", res.url, &["mimo-"])
        } else {
            extract_model_ids(res.body, "xiaomi", res.url)
        };
        models.retain(|m| is_allowed_xiaomi_id(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_xiaomi_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if !lower.starts_with("mimo-") {
        return false;
    }
    if lower.ends_with("-latest") || lower.ends_with("-base") || lower.ends_with("-mtps") {
        return false;
    }
    !matches!(
        lower.as_str(),
        "mimo-code" | "mimo-claw" | "mimo-desktop" | "mimo-studio"
    ) && !lower.starts_with("mimo-api-")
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
        let Some(slug) = raw_id.strip_prefix("XiaomiMiMo/") else {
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
            !base.to_ascii_lowercase().starts_with("xiaomimimo/")
        });
        if has_third_party_base {
            disallowed.insert(slug.to_ascii_lowercase());
        }
    }
    disallowed
}

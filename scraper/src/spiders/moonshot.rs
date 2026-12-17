use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const MOONSHOT_PREFIXES: &[&str] = &["kimi-", "moonshot-"];

pub struct MoonshotSpider;

impl Spider for MoonshotSpider {
    fn name(&self) -> &str {
        "moonshot"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.kimi.ai/docs/models".into(),
            "https://platform.kimi.ai/docs/models.md".into(),
            "https://platform.kimi.ai/docs/pricing/chat".into(),
            "https://huggingface.co/api/models?author=moonshotai&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let disallowed = disallowed_hf_slugs(res.body);
            let mut models =
                extract_hf_models(res.body, "moonshot", &["moonshotai/"], MOONSHOT_PREFIXES)?;
            models.retain(|m| is_allowed_moonshot_id(&m.id) && !disallowed.contains(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "moonshot", res.url, MOONSHOT_PREFIXES)
        } else {
            extract_model_ids(res.body, "moonshot", res.url)
        };
        models.retain(|m| is_allowed_moonshot_id(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_moonshot_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    MOONSHOT_PREFIXES.iter().any(|p| lower.starts_with(p))
        && !lower.ends_with("-latest")
        && !lower.ends_with("-base")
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
        let Some(slug) = raw_id.strip_prefix("moonshotai/") else {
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
            !base.to_ascii_lowercase().starts_with("moonshotai/")
        });
        if has_third_party_base {
            disallowed.insert(slug.to_ascii_lowercase());
        }
    }
    disallowed
}

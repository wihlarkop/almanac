use anyhow::Result;
use std::collections::{HashMap, HashSet};

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::hf::extract_hf_models;

pub struct SenseTimeSpider;

impl Spider for SenseTimeSpider {
    fn name(&self) -> &str {
        "sensetime"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=sensenova&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let disallowed = disallowed_sensetime_slugs(res.body);
        let mut models = extract_hf_models(
            res.body,
            "sensetime",
            &["sensenova/"],
            &["sensenova-", "interactiveomni-", "piccolo-"],
        )?;
        models.retain(|m| is_allowed_sensetime_id(&m.id) && !disallowed.contains(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_sensetime_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    !(lower.ends_with("-latest")
        || lower.ends_with("-base")
        || lower.ends_with("-dflash2")
        || lower.ends_with("-native")
        || lower.ends_with("-8step-preview")
        || lower.ends_with("-tailsteer")
        || lower.ends_with("-sft"))
}

/// Excludes third-party fine-tunes (e.g. InternVL3 / Qwen / MiniMax / BAGEL bases)
/// including two-hop derivatives within `sensenova/`, as well as quantized/adapter tags.
fn disallowed_sensetime_slugs(body: &str) -> HashSet<String> {
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(body) else {
        return HashSet::new();
    };
    let mut parents_by_raw: HashMap<String, Vec<String>> = HashMap::new();
    let mut disallowed_raw: HashSet<String> = HashSet::new();

    for entry in entries {
        let Some(raw_id) = entry["id"].as_str().or_else(|| entry["modelId"].as_str()) else {
            continue;
        };
        let raw_lower = raw_id.to_ascii_lowercase();
        let Some(tags) = entry["tags"].as_array() else {
            continue;
        };
        for tag in tags.iter().filter_map(|t| t.as_str()) {
            let Some(rest) = tag.strip_prefix("base_model:") else {
                continue;
            };
            if rest.starts_with("quantized:") || rest.starts_with("adapter:") {
                disallowed_raw.insert(raw_lower.clone());
            }
            let base = rest
                .rsplit_once(':')
                .map_or(rest, |(_, b)| b)
                .to_ascii_lowercase();
            if !base.starts_with("sensenova/") {
                disallowed_raw.insert(raw_lower.clone());
            } else {
                parents_by_raw
                    .entry(raw_lower.clone())
                    .or_default()
                    .push(base);
            }
        }
    }

    // Propagate third-party derivation across chained sensenova/ -> sensenova/ finetunes.
    for _ in 0..4 {
        let mut added = false;
        for (raw_lower, parents) in &parents_by_raw {
            if !disallowed_raw.contains(raw_lower)
                && parents.iter().any(|p| disallowed_raw.contains(p))
            {
                disallowed_raw.insert(raw_lower.clone());
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    disallowed_raw
        .into_iter()
        .filter_map(|r| r.strip_prefix("sensenova/").map(str::to_string))
        .collect()
}

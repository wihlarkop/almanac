use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const STEPFUN_PREFIXES: &[&str] = &[
    "step-",
    "stepaudio-",
    "stepvideo-",
    "step1",
    "step2",
    "step3",
];

pub struct StepFunSpider;

impl Spider for StepFunSpider {
    fn name(&self) -> &str {
        "stepfun"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.stepfun.com/docs/zh/guides/models/list.md".into(),
            "https://platform.stepfun.com/docs/zh/guides/pricing/details.md".into(),
            "https://platform.stepfun.com/docs/zh/guides/models/deprecations.md".into(),
            "https://platform.stepfun.com/docs/zh/guides/models/audio.md".into(),
            "https://huggingface.co/api/models?author=stepfun-ai&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let disallowed = disallowed_hf_slugs(res.body);
            let mut models =
                extract_hf_models(res.body, "stepfun", &["stepfun-ai/"], STEPFUN_PREFIXES)?;
            models.retain(|m| is_allowed_stepfun_id(&m.id) && !disallowed.contains(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let candidates = if res.url.ends_with(".md") {
            extract_markdown_models(res.body, "stepfun", res.url, STEPFUN_PREFIXES)
                .into_iter()
                .chain(extract_model_ids(res.body, "stepfun", res.url))
                .collect::<Vec<_>>()
        } else {
            extract_model_ids(res.body, "stepfun", res.url)
        };
        for m in candidates {
            let lower = m.id.to_ascii_lowercase();
            if is_allowed_stepfun_id(&lower) && seen.insert(lower) {
                models.push(m);
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_stepfun_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if !STEPFUN_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return false;
    }
    !(lower.ends_with("-latest")
        || lower.ends_with("-base")
        || lower.ends_with("-base-midtrain")
        || lower.ends_with("-pretrain")
        || lower.starts_with("step-plan-"))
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
        let Some(slug) = raw_id.strip_prefix("stepfun-ai/") else {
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
            !base.to_ascii_lowercase().starts_with("stepfun-ai/")
        });
        if has_third_party_base {
            disallowed.insert(slug.to_ascii_lowercase());
        }
    }
    disallowed
}

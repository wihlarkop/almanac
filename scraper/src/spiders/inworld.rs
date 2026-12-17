use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

pub struct InworldSpider;

fn normalize_inworld_id(id: &str) -> String {
    let trimmed = id.trim_end_matches('.');
    // Official docs write `inworld-tts-1.5-{max,mini}` while catalog IDs use hyphens.
    if let Some(rest) = trimmed.strip_prefix("inworld-tts-1.5-") {
        format!("inworld-tts-1-5-{rest}")
    } else {
        trimmed.to_string()
    }
}

fn is_allowed_inworld_id(id: &str) -> bool {
    id.starts_with("inworld-")
        && !id.ends_with("-latest")
        && !matches!(
            id,
            "inworld-ai"
                | "inworld-api"
                | "inworld-docs"
                | "inworld-sdk"
                | "inworld-studio"
                | "inworld-cloud"
                | "inworld-pricing"
                | "inworld-mcp"
                | "inworld-cli"
                | "inworld-tts"
                | "inworld-router"
                | "inworld-agents"
        )
}

impl Spider for InworldSpider {
    fn name(&self) -> &str {
        "inworld"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.inworld.ai/models.md".into(),
            "https://docs.inworld.ai/tts/tts-models.md".into(),
            "https://docs.inworld.ai/llms.txt".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "inworld", res.url, &["inworld-"])
            .into_iter()
            .chain(extract_model_ids(res.body, "inworld", res.url))
        {
            m.id = normalize_inworld_id(&m.id);
            if is_allowed_inworld_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

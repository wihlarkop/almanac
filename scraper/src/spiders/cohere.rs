use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

pub struct CohereSpider;

impl Spider for CohereSpider {
    fn name(&self) -> &str {
        "cohere"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.cohere.com/v2/docs/models".into(),
            "https://cohere.com/pricing".into(),
            "https://docs.cohere.com/v2/llms.txt".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let models = if res.url.ends_with(".txt") {
            extract_llms_txt_models(res.body, res.url)
        } else {
            let mut extracted = extract_model_ids(res.body, "cohere", res.url);
            let strict_prefix = res.url.contains("cohere.com/pricing");
            extracted.retain(|m| is_cohere_model_id(&m.id, strict_prefix));
            extracted
        };
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_cohere_model_id(id: &str, require_known_prefix: bool) -> bool {
    const PREFIXES: &[&str] = &[
        "command-",
        "embed-",
        "rerank-",
        "c4ai-",
        "tiny-aya-",
        "north-",
        "cohere-transcribe-",
    ];

    if id.ends_with("-latest") || id.contains(':') || id.starts_with("cohere.") {
        return false;
    }
    // Keep real `cohere-transcribe-*` audio model IDs while rejecting
    // deployment-namespace IDs such as `cohere-rerank-v4-pro`.
    if id.starts_with("cohere-transcribe") || id.starts_with("north-") {
        return true;
    }
    if id.starts_with("cohere-") {
        return false;
    }
    if require_known_prefix {
        return PREFIXES.iter().any(|p| id.starts_with(p));
    }
    true
}

fn extract_llms_txt_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for raw in body.split_whitespace() {
        let token = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if looks_like_model_id(token)
            && is_cohere_model_id(token, true)
            && seen.insert(token.to_string())
        {
            models.push(ScrapedModel {
                id: token.to_string(),
                provider: "cohere".into(),
                source_url: source_url.to_string(),
                ..Default::default()
            });
        }
    }
    models
}

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const COHERE_PREFIXES: &[&str] = &[
    "command-",
    "embed-",
    "rerank-",
    "c4ai-",
    "tiny-aya-",
    "aya-",
    "north-",
    "cohere-transcribe-",
];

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
            "https://docs.cohere.com/llms.txt".into(),
            "https://huggingface.co/api/models?author=CohereLabs&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "cohere", &["CohereLabs/"], COHERE_PREFIXES)?;
            models.retain(|m| is_cohere_model_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        if !is_html_document(res.body) {
            for m in extract_markdown_models(res.body, "cohere", res.url, COHERE_PREFIXES) {
                if is_cohere_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
        }
        for m in extract_model_ids(res.body, "cohere", res.url) {
            if is_cohere_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_cohere_model_id(id: &str) -> bool {
    if id.ends_with("-latest")
        || id.ends_with('.')
        || id.ends_with('-')
        || id.ends_with('_')
        || id.contains(':')
        || id.starts_with("cohere.")
    {
        return false;
    }
    // Keep real `cohere-transcribe-*` audio model IDs while rejecting
    // deployment-namespace IDs such as `cohere-rerank-v4-pro`.
    if id.starts_with("cohere-transcribe-") {
        return true;
    }
    if id.starts_with("cohere-") {
        return false;
    }
    COHERE_PREFIXES.iter().any(|p| id.starts_with(p))
}

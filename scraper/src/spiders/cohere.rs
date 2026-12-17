use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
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
        // Note: `https://cohere.com/pricing` is preserved in `start_urls()` so
        // Cohere's unsupported static pricing page continues to be reported as
        // honest partial coverage rather than artificially inflating `complete`.
        vec![
            "https://docs.cohere.com/docs/models.md".into(),
            "https://cohere.com/pricing".into(),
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
            // Extract backticked canonical model IDs from Markdown tables/prose
            // rather than relative doc link slugs like `(command-a)`.
            for id in extract_backtick_ids(res.body) {
                if is_cohere_model_id(&id) && seen.insert(id.clone()) {
                    models.push(ScrapedModel {
                        id,
                        provider: "cohere".into(),
                        source_url: res.url.into(),
                        ..Default::default()
                    });
                }
            }
        } else {
            for m in extract_model_ids(res.body, "cohere", res.url) {
                if is_cohere_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn extract_backtick_ids(body: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut in_fence = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let mut rest = line;
        while let Some(start) = rest.find('`') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('`') else {
                break;
            };
            let token = after[..end].trim().to_ascii_lowercase();
            rest = &after[end + 1..];
            if looks_like_model_id(&token) {
                ids.push(token);
            }
        }
    }
    ids
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_cohere_model_id(id: &str) -> bool {
    if id.ends_with("-latest")
        || id.ends_with("-vllm")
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

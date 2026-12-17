use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};

const NVIDIA_PREFIXES: &[&str] = &[
    "nemotron",
    "nvidia-nemotron",
    "llama-3.1-nemotron",
    "llama-3.3-nemotron",
    "llama3.1-nemotron",
    "llama-embed-nemotron",
    "cosmos-",
    "cosmos3-",
    "parakeet-",
    "parakeet_",
    "multitalker-parakeet",
    "canary-",
    "nv-embed",
    "vila-",
];

pub struct NvidiaSpider;

impl Spider for NvidiaSpider {
    fn name(&self) -> &str {
        "nvidia"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.nvidia.com/nim/large-language-models/reference/support-matrix".into(),
            "https://huggingface.co/api/models?author=nvidia&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=nvidia&search=nemotron&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=nvidia&search=parakeet&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=nvidia&search=cosmos&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "nvidia", &["nvidia/"], NVIDIA_PREFIXES)?;
            models.retain(|m| is_nvidia_first_party(&m.id) && !is_nvidia_packaging_variant(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();

        // NIM support-matrix lists first-party models inside `<code>nvidia/<slug></code>`,
        // which `extract_model_ids` skips because of `/`. Extract `nvidia/<slug>` explicitly
        // while excluding third-party NIM models (`apriel-nemotron-*`, `meta/*`, `deepseek-ai/*`, etc.).
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, td") {
            for el in doc.select(&sel) {
                let text = el.text().collect::<String>();
                collect_nvidia_nim_refs(&text, res.url, &mut seen, &mut models);
            }
        }

        for mut m in extract_model_ids(res.body, "nvidia", res.url) {
            let lower = m.id.to_ascii_lowercase();
            if is_nvidia_first_party(&lower)
                && !is_nvidia_packaging_variant(&lower)
                && seen.insert(lower.clone())
            {
                m.id = lower;
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_nvidia_first_party(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if lower.starts_with("apriel-") || lower.ends_with("-latest") {
        return false;
    }
    NVIDIA_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn is_nvidia_packaging_variant(id: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "-dgx-spark",
        "-vr-nvl72",
        "-solospec",
        "-base",
        "-4gb",
        "-2gb",
        "-4step",
        "-mxfp8",
    ];
    SUFFIXES.iter().any(|s| id.ends_with(s))
}

fn collect_nvidia_nim_refs(
    input: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
    models: &mut Vec<ScrapedModel>,
) {
    let lower_input = input.to_ascii_lowercase();
    let mut rest = lower_input.as_str();
    while let Some(idx) = rest.find("nvidia/") {
        let after = &rest[idx + "nvidia/".len()..];
        let end = after
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '_' | '-'))
            .unwrap_or(after.len());
        let slug = after[..end].trim_end_matches('.');
        if looks_like_model_id(slug)
            && is_nvidia_first_party(slug)
            && !is_nvidia_packaging_variant(slug)
            && seen.insert(slug.to_string())
        {
            models.push(ScrapedModel {
                id: slug.to_string(),
                provider: "nvidia".into(),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
        rest = &after[end..];
    }
}

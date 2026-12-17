use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_follow_links, extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://dev.meta.ai/docs/models.md";
const PRICING_MD_URL: &str = "https://dev.meta.ai/docs/pricing-rate-limits.md";
const MODEL_CARDS_URL: &str = "https://dev.meta.ai/llama/docs/model-cards-and-prompt-formats";
const HF_LLAMA_URL: &str =
    "https://huggingface.co/api/models?author=meta-llama&sort=lastModified&direction=-1&limit=100";
const HF_MUSE_URL: &str =
    "https://huggingface.co/api/models?author=meta-models&sort=lastModified&direction=-1&limit=100";

const META_PREFIXES: &[&str] = &[
    "llama-",
    "llama3",
    "llama4",
    "codellama-",
    "meta-llama-",
    "muse-",
    "sam-",
];

pub struct MetaSpider;

impl Spider for MetaSpider {
    fn name(&self) -> &str {
        "meta"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            PRICING_MD_URL.into(),
            MODEL_CARDS_URL.into(),
            HF_LLAMA_URL.into(),
            HF_MUSE_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let org_prefixes: &[&str] = if res.url.contains("author=meta-models") {
                &["meta-models/"]
            } else {
                &["meta-llama/"]
            };
            let raw_items = extract_hf_models(res.body, "meta", org_prefixes, META_PREFIXES)?;
            let mut seen = HashSet::new();
            let mut items = Vec::new();
            for mut m in raw_items {
                if is_meta_hf_artifact(&m.id) {
                    continue;
                }
                m.id = normalize_meta_id(&m.id);
                if is_meta_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
            return Ok(SpiderOutput::new().items(items));
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        if !is_html_document(res.body) {
            // Official `dev.meta.ai/docs/*.md` pages enclose exact API model IDs in backticks
            // (e.g. `` `muse-wonder-1.0` ``, `` `sam-3.1` ``). Extracting only backticked IDs
            // avoids prose/link slugs like `muse-code` or `muse-video-2-guide`.
            for m in extract_backticked_meta_models(res.body, res.url) {
                if seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        } else {
            for mut m in extract_model_ids(res.body, "meta", res.url) {
                m.id = normalize_meta_id(&m.id);
                if is_meta_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        }

        let trimmed_url = res.url.trim_end_matches('/');
        let mut follow_urls = Vec::new();
        if trimmed_url == MODEL_CARDS_URL {
            for url in extract_follow_links(res.body, "https://dev.meta.ai", "/model-cards") {
                if follow_urls.len() >= 7 {
                    break;
                }
                let t = url.trim_end_matches('/');
                if t != MODEL_CARDS_URL && !follow_urls.contains(&url) {
                    follow_urls.push(url);
                }
            }
        }

        Ok(SpiderOutput { items, follow_urls })
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn normalize_meta_id(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("meta-llama-") {
        format!("llama-{rest}")
    } else {
        lower
    }
}

fn is_meta_hf_artifact(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.ends_with("-original")
        || lower.ends_with("-fp8")
        || lower.ends_with("-int4")
        || lower.ends_with("_eo8")
        || lower.ends_with("-assistant")
        || lower.ends_with("-pte")
        || lower.contains("-fp8-")
}

fn is_meta_model_id(id: &str) -> bool {
    if !META_PREFIXES.iter().any(|p| id.starts_with(p))
        || id.ends_with("-latest")
        || id.ends_with("-contributor")
        || id.ends_with('.')
        || id.ends_with('-')
        || id.ends_with('_')
    {
        return false;
    }
    const DOC_NOISE_SUFFIXES: &[&str] = &[
        "-recipes",
        "-models",
        "-theme",
        "-enhancements",
        "-agentic-system",
        "-code",
    ];
    if DOC_NOISE_SUFFIXES.iter().any(|s| id.ends_with(s)) {
        return false;
    }
    // `muse-*` and `sam-*` API/open-weight IDs always carry a version or parameter size digit.
    if (id.starts_with("muse-") || id.starts_with("sam-"))
        && !id.chars().any(|c| c.is_ascii_digit())
    {
        return false;
    }
    true
}

fn extract_backticked_meta_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        let snippet = &after[..end];
        rest = &after[end + 1..];

        for raw in snippet.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
            let candidate = raw.trim().to_ascii_lowercase();
            let normalized = candidate
                .strip_prefix("meta-models/")
                .map(str::to_string)
                .unwrap_or_else(|| normalize_meta_id(&candidate));
            if looks_like_model_id(&normalized)
                && is_meta_model_id(&normalized)
                && !is_meta_hf_artifact(&normalized)
                && seen.insert(normalized.clone())
            {
                out.push(ScrapedModel {
                    id: normalized,
                    provider: "meta".into(),
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        }
    }
    out
}

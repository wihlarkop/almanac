use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_follow_links, extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://dev.meta.ai/llms.txt";
const MODEL_CARDS_URL: &str = "https://dev.meta.ai/llama/docs/model-cards-and-prompt-formats";
const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=meta-llama&sort=lastModified&direction=-1&limit=100";

const META_PREFIXES: &[&str] = &["llama-", "llama3", "llama4", "codellama-", "meta-llama-"];

pub struct MetaSpider;

impl Spider for MetaSpider {
    fn name(&self) -> &str {
        "meta"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            LLMS_TXT_URL.into(),
            MODEL_CARDS_URL.into(),
            HF_MODELS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut items = extract_hf_models(res.body, "meta", &["meta-llama/"], META_PREFIXES)?;
            items.retain(|m| is_meta_model_id(&m.id));
            return Ok(SpiderOutput::new().items(items));
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        if !is_html_document(res.body) {
            for m in extract_markdown_models(res.body, "meta", res.url, META_PREFIXES) {
                if is_meta_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        }
        for m in extract_model_ids(res.body, "meta", res.url) {
            if is_meta_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }

        let trimmed_url = res.url.trim_end_matches('/');
        let mut follow_urls = Vec::new();
        if trimmed_url == LLMS_TXT_URL {
            for url in extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["/llama/docs/", "/docs/models"],
                24,
            ) {
                if !url.ends_with(".md") {
                    continue;
                }
                if follow_urls.len() >= 8 {
                    break;
                }
                let t = url.trim_end_matches('/');
                if t != LLMS_TXT_URL && t != MODEL_CARDS_URL && !follow_urls.contains(&url) {
                    follow_urls.push(url);
                }
            }
        } else if trimmed_url == MODEL_CARDS_URL {
            for url in extract_follow_links(res.body, "https://dev.meta.ai", "/model-cards") {
                if follow_urls.len() >= 7 {
                    break;
                }
                let t = url.trim_end_matches('/');
                if t != LLMS_TXT_URL && t != MODEL_CARDS_URL && !follow_urls.contains(&url) {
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

fn is_meta_model_id(id: &str) -> bool {
    META_PREFIXES.iter().any(|p| id.starts_with(p))
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

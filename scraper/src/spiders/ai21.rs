use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const OVERVIEW_URL: &str = "https://docs.ai21.com/docs/overview.md";
const JAMBA_MODELS_URL: &str = "https://docs.ai21.com/docs/jamba-foundation-models.md";
const PRICING_URL: &str = "https://www.ai21.com/pricing/";
const LLMS_TXT_URL: &str = "https://docs.ai21.com/llms.txt";
const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=ai21labs&sort=lastModified&direction=-1&limit=100";

pub struct Ai21Spider;

impl Spider for Ai21Spider {
    fn name(&self) -> &str {
        "ai21"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            JAMBA_MODELS_URL.into(),
            OVERVIEW_URL.into(),
            PRICING_URL.into(),
            LLMS_TXT_URL.into(),
            HF_MODELS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "ai21", &["ai21labs/"], &["jamba-"])?;
            models.retain(|m| is_ai21_model_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        if !is_html_document(res.body) {
            for m in extract_markdown_models(res.body, "ai21", res.url, &["jamba-"]) {
                if is_ai21_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        }
        for m in extract_model_ids(res.body, "ai21", res.url) {
            if is_ai21_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }

        let mut follow_urls = Vec::new();
        if res.url.trim_end_matches('/') == LLMS_TXT_URL {
            for url in extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["/docs/jamba", "/docs/models", "jamba"],
                10,
            ) {
                let t = url.trim_end_matches('/');
                if t != LLMS_TXT_URL
                    && t != OVERVIEW_URL
                    && t != JAMBA_MODELS_URL
                    && !follow_urls.contains(&url)
                {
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

fn is_ai21_model_id(id: &str) -> bool {
    id.starts_with("jamba-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://docs.reka.ai/chat/models.md";

pub struct RekaSpider;

impl Spider for RekaSpider {
    fn name(&self) -> &str {
        "reka"
    }

    fn start_urls(&self) -> Vec<String> {
        // Note: `https://docs.reka.ai/pricing.md` delegates per-model token rates
        // to the JS-rendered `https://developer.reka.ai/models` catalog and
        // authenticated `GET /v1/models`, so Reka token pricing stays unsupported
        // under static scraping.
        vec![MODELS_MD_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        if !is_html_document(res.body) {
            for m in extract_markdown_models(res.body, "reka", res.url, &["reka-"]) {
                if is_reka_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
        }
        for m in extract_model_ids(res.body, "reka", res.url) {
            if is_reka_model_id(&m.id) && seen.insert(m.id.clone()) {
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

fn is_reka_model_id(id: &str) -> bool {
    id.starts_with("reka-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

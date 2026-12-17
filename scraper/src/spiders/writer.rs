use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://dev.writer.com/home/models.md";

pub struct WriterSpider;

impl Spider for WriterSpider {
    fn name(&self) -> &str {
        "writer"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![MODELS_MD_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        if !is_html_document(res.body) {
            for m in extract_markdown_models(res.body, "writer", res.url, &["palmyra-"]) {
                if is_writer_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        }
        for m in extract_model_ids(res.body, "writer", res.url) {
            if is_writer_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }

        Ok(SpiderOutput::new().items(items))
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_writer_model_id(id: &str) -> bool {
    id.starts_with("palmyra-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

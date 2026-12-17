use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://docs.inceptionlabs.ai/get-started/models.md";
const DECISIONS_MD_URL: &str = "https://docs.inceptionlabs.ai/capabilities/decisions.md";
const LLMS_TXT_URL: &str = "https://docs.inceptionlabs.ai/llms.txt";

pub struct InceptionSpider;

impl Spider for InceptionSpider {
    fn name(&self) -> &str {
        "inception"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            DECISIONS_MD_URL.into(),
            LLMS_TXT_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let is_html = is_html_document(res.body);

        if !is_html {
            for m in extract_markdown_models(res.body, "inception", res.url, &["mercury-"]) {
                if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
            if has_bare_mercury_markdown(res.body) && seen.insert("mercury".to_string()) {
                models.push(bare_mercury(res.url));
            }
        } else if has_bare_mercury_html(res.body) && seen.insert("mercury".to_string()) {
            models.push(bare_mercury(res.url));
        }

        for m in extract_model_ids(res.body, "inception", res.url) {
            if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn bare_mercury(source_url: &str) -> ScrapedModel {
    ScrapedModel {
        id: "mercury".into(),
        provider: "inception".into(),
        source_url: source_url.into(),
        ..Default::default()
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_inception_model_id(id: &str) -> bool {
    (id == "mercury" || id.starts_with("mercury-"))
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

fn has_bare_mercury_markdown(body: &str) -> bool {
    body.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\''
            )
    })
    .any(|tok| tok.trim().eq_ignore_ascii_case("mercury"))
}

fn has_bare_mercury_html(html: &str) -> bool {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("code, pre").unwrap();
    doc.select(&sel).any(|el| {
        el.text()
            .collect::<String>()
            .split_whitespace()
            .any(|tok| tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == "mercury")
    })
}

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://docs.perplexity.ai/docs/agent-api/models.md";
const SONAR_MODELS_MD_URL: &str = "https://docs.perplexity.ai/docs/sonar/models.md";
const PRICING_MD_URL: &str = "https://docs.perplexity.ai/docs/getting-started/pricing.md";

const PERPLEXITY_PREFIXES: &[&str] = &["sonar-", "pplx-decider-"];

pub struct PerplexitySpider;

impl Spider for PerplexitySpider {
    fn name(&self) -> &str {
        "perplexity"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            SONAR_MODELS_MD_URL.into(),
            PRICING_MD_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let is_html = is_html_document(res.body);

        if !is_html {
            for m in extract_markdown_models(res.body, "perplexity", res.url, PERPLEXITY_PREFIXES) {
                if is_perplexity_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
            if has_bare_sonar_markdown(res.body) && seen.insert("sonar".to_string()) {
                models.push(bare_sonar(res.url));
            }
        } else if has_bare_sonar_html(res.body) && seen.insert("sonar".to_string()) {
            models.push(bare_sonar(res.url));
        }

        for m in extract_model_ids(res.body, "perplexity", res.url) {
            if is_perplexity_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn bare_sonar(source_url: &str) -> ScrapedModel {
    ScrapedModel {
        id: "sonar".into(),
        provider: "perplexity".into(),
        source_url: source_url.into(),
        ..Default::default()
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn has_bare_sonar_markdown(body: &str) -> bool {
    body.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\''
            )
    })
    .any(|tok| tok.trim().eq_ignore_ascii_case("sonar"))
}

fn has_bare_sonar_html(html: &str) -> bool {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("code, pre").unwrap();
    doc.select(&sel).any(|el| {
        el.text()
            .collect::<String>()
            .split_whitespace()
            .any(|tok| tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == "sonar")
    })
}

fn is_perplexity_model_id(id: &str) -> bool {
    !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
        && (id == "sonar" || PERPLEXITY_PREFIXES.iter().any(|p| id.starts_with(p)))
}

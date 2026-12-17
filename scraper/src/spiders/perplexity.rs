use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://docs.perplexity.ai/docs/agent-api/models.md";
const MIGRATE_SONAR_MD_URL: &str =
    "https://docs.perplexity.ai/docs/agent-api/migrate-from-sonar/overview.md";
const PRICING_MD_URL: &str = "https://docs.perplexity.ai/docs/getting-started/pricing.md";
const DECISIONS_MD_URL: &str = "https://docs.perplexity.ai/docs/decisions/decisions.md";
const EMBEDDINGS_MD_URL: &str =
    "https://docs.perplexity.ai/docs/embeddings/contextualized-embeddings.md";

const PERPLEXITY_PREFIXES: &[&str] = &["sonar-", "pplx-decider-", "pplx-embed-", "hydra-"];

pub struct PerplexitySpider;

impl Spider for PerplexitySpider {
    fn name(&self) -> &str {
        "perplexity"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            MIGRATE_SONAR_MD_URL.into(),
            PRICING_MD_URL.into(),
            DECISIONS_MD_URL.into(),
            EMBEDDINGS_MD_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let is_html = is_html_document(res.body);

        if !is_html {
            for id in extract_perplexity_backtick_ids(res.body) {
                if is_perplexity_model_id(&id) && seen.insert(id.clone()) {
                    models.push(ScrapedModel {
                        id,
                        provider: "perplexity".into(),
                        source_url: res.url.into(),
                        ..Default::default()
                    });
                }
            }
        } else {
            if has_bare_sonar_html(res.body) && seen.insert("sonar".to_string()) {
                models.push(bare_sonar(res.url));
            }
            for m in extract_model_ids(res.body, "perplexity", res.url) {
                if is_perplexity_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn extract_perplexity_backtick_ids(body: &str) -> Vec<String> {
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
            let raw = after[..end].trim().to_ascii_lowercase();
            rest = &after[end + 1..];
            let normalized = raw.strip_prefix("perplexity/").unwrap_or(&raw);
            if normalized == "sonar" || looks_like_model_id(normalized) {
                ids.push(normalized.to_string());
            }
        }
    }
    ids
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
        && (id == "sonar"
            || id == "guardian-1-decider"
            || PERPLEXITY_PREFIXES.iter().any(|p| id.starts_with(p)))
}

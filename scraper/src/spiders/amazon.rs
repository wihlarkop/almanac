use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

pub struct AmazonSpider;

impl Spider for AmazonSpider {
    fn name(&self) -> &str {
        "amazon"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.aws.amazon.com/bedrock/latest/userguide/models-supported.html".into(),
            "https://docs.aws.amazon.com/nova/latest/userguide/what-is-nova.html".into(),
            "https://docs.aws.amazon.com/bedrock/latest/userguide/model-lifecycle.html".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "amazon", res.url) {
            if is_amazon_first_party_id(&m.id) {
                let canonical = m.id.trim_start_matches("amazon.").to_string();
                if seen.insert(canonical.clone()) {
                    m.id = canonical;
                    models.push(m);
                }
            }
        }

        // Bedrock tables, lists, links, and prose often include version suffixes like
        // `amazon.nova-2-lite-v1:0`, which `looks_like_model_id` rejects because of `:`.
        // Scan elements and hrefs for `amazon.nova-*` / `amazon.titan-*` and strip `:N`.
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, a[href], td, th, li, p") {
            for el in doc.select(&sel) {
                let text: String = el.text().collect();
                collect_amazon_tokens(&text, res.url, &mut seen, &mut models);
                if let Some(href) = el.value().attr("href") {
                    collect_amazon_tokens(href, res.url, &mut seen, &mut models);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_amazon_first_party_id(id: &str) -> bool {
    (id.starts_with("amazon.nova-") || id.starts_with("amazon.titan-"))
        && !id.ends_with("-latest")
        && !id.ends_with(".html")
}

fn collect_amazon_tokens(
    input: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
    models: &mut Vec<ScrapedModel>,
) {
    for raw in input.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '/' | '#'
            )
    }) {
        let trimmed = raw
            .trim_matches(|c: char| !c.is_alphanumeric() && c != ':' && c != '.' && c != '-')
            .trim_end_matches('.');
        let base = trimmed.split(':').next().unwrap_or("").to_ascii_lowercase();
        if is_amazon_first_party_id(&base) && looks_like_model_id(&base) {
            let canonical = base.trim_start_matches("amazon.").to_string();
            if seen.insert(canonical.clone()) {
                models.push(ScrapedModel {
                    id: canonical,
                    provider: "amazon".into(),
                    source_url: source_url.into(),
                    ..Default::default()
                });
            }
        }
    }
}

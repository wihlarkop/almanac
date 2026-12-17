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
            "https://docs.aws.amazon.com/bedrock/latest/userguide/model-cards-amazon.md".into(),
            "https://docs.aws.amazon.com/bedrock/latest/userguide/rerank-supported.md".into(),
            "https://docs.aws.amazon.com/bedrock/latest/userguide/titan-models.md".into(),
            "https://docs.aws.amazon.com/nova/latest/userguide/what-is-nova.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        if res.url.ends_with(".md") {
            collect_amazon_tokens(res.body, res.url, &mut seen, &mut models);
        } else {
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
            // Scan elements and hrefs for `amazon.{nova,titan,rerank,ergo}-*` and strip `:N`.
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
        }

        let follow_urls = extract_amazon_follow_urls(res.url, res.body);
        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

fn is_amazon_first_party_id(id: &str) -> bool {
    (id.starts_with("amazon.nova-")
        || id.starts_with("amazon.titan-")
        || id.starts_with("amazon.rerank-")
        || id.starts_with("amazon.ergo-"))
        && !id.ends_with("-latest")
        && !id.ends_with(".html")
        && !id.ends_with(".md")
}

fn strip_geo_routing_prefix(token: &str) -> &str {
    for prefix in ["us.", "eu.", "ap.", "global."] {
        if let Some(rest) = token.strip_prefix(prefix)
            && rest.starts_with("amazon.")
        {
            return rest;
        }
    }
    token
}

fn extract_amazon_follow_urls(source_url: &str, body: &str) -> Vec<String> {
    const BASE: &str = "https://docs.aws.amazon.com/bedrock/latest/userguide/";
    let is_amazon_cards = source_url.ends_with("/model-cards-amazon.md");
    let is_titan_index = source_url.ends_with("/titan-models.md");
    if !is_amazon_cards && !is_titan_index {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find("](") {
        let after = &rest[open + 2..];
        let Some(close) = after.find(')') else {
            break;
        };
        let target = after[..close].trim();
        rest = &after[close + 1..];

        let keep = if is_amazon_cards {
            target.starts_with("model-card-amazon-") && target.ends_with(".md")
        } else {
            target.starts_with("titan-") && target.ends_with(".md")
        };
        if !keep {
            continue;
        }
        let full = format!("{BASE}{target}");
        if seen.insert(full.clone()) {
            urls.push(full);
            if urls.len() >= 16 {
                break;
            }
        }
    }
    urls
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
                '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '/' | '#' | '='
            )
    }) {
        let trimmed = raw
            .trim_matches(|c: char| !c.is_alphanumeric() && c != ':' && c != '.' && c != '-')
            .trim_end_matches('.');
        let lower = trimmed.to_ascii_lowercase();
        let unprefixed = strip_geo_routing_prefix(&lower);
        let base = unprefixed.split(':').next().unwrap_or("");
        if is_amazon_first_party_id(base) && looks_like_model_id(base) {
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

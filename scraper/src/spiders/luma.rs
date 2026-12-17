use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use std::collections::HashSet;

const DOCS_LLMS_TXT_URL: &str = "https://docs.lumalabs.ai/llms.txt";
const ROOT_LLMS_TXT_URL: &str = "https://lumalabs.ai/llms.txt";
const PRICING_MD_URL: &str = "https://lumalabs.ai/pricing.md";
const API_PAGE_URL: &str = "https://lumalabs.ai/api";

const ALLOWED_PREFIXES: &[&str] = &["ray-", "photon-", "dream-machine", "uni-"];

pub struct LumaSpider;

fn normalize_luma_id(raw: &str) -> String {
    let trimmed = raw
        .trim_end_matches('.')
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.')
        .to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("ray")
        && rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
    {
        return format!("ray-{rest}");
    }
    trimmed
}

fn is_valid_catalog_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && !id.ends_with(['.', '_', '-'])
        && !id.contains("..")
        && !id.contains("--")
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn is_allowed_luma_id(id: &str) -> bool {
    is_valid_catalog_id(id)
        && ALLOWED_PREFIXES.iter().any(|p| id.starts_with(p))
        && id.bytes().any(|b| b.is_ascii_digit())
        && !id.ends_with("-latest")
        && !id.ends_with("-api")
        && !id.ends_with("-docs")
        && !id.ends_with("-eval")
        && !id.ends_with("-toggle")
        && !matches!(id, "ray-3-2" | "uni-1-1-api")
}

impl Spider for LumaSpider {
    fn name(&self) -> &str {
        "luma"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            DOCS_LLMS_TXT_URL.into(),
            ROOT_LLMS_TXT_URL.into(),
            PRICING_MD_URL.into(),
            API_PAGE_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == DOCS_LLMS_TXT_URL {
            extract_llms_txt_follow_links(res.body, res.url, &[".md"], 40)
                .into_iter()
                .filter(|u| u.ends_with(".md"))
                .take(12)
                .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "luma", res.url, ALLOWED_PREFIXES)
            .into_iter()
            .chain(extract_model_ids(res.body, "luma", res.url))
        {
            m.id = normalize_luma_id(&m.id);
            if is_allowed_luma_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Catch `Ray3.2` / `Ray3.14` written without a hyphen in `lumalabs.ai/llms.txt` and `/pricing.md`.
        for raw in res.body.split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\''
                )
        }) {
            let candidate = normalize_luma_id(raw);
            if is_allowed_luma_id(&candidate) && seen.insert(candidate.clone()) {
                models.push(ScrapedModel {
                    id: candidate,
                    provider: "luma".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

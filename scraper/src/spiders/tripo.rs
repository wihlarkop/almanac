use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://developers.tripo3d.ai/llms.txt";
const MODELS_VERSIONS_MD_URL: &str = "https://developers.tripo3d.ai/en/docs/models-and-versions.md";
const DEPRECATIONS_MD_URL: &str =
    "https://developers.tripo3d.ai/en/blog/legacy-model-deprecation.md";
const STANDARD_MD_URL: &str =
    "https://developers.tripo3d.ai/en/docs/generation-text-to-model/standard.md";
const P_MD_URL: &str = "https://developers.tripo3d.ai/en/docs/generation-text-to-model/p.md";

pub struct TripoSpider;

fn is_allowed_tripo_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 64 || id.ends_with("-latest") || id.ends_with("-light") {
        return false;
    }
    let valid_chars = id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_'));
    if !valid_chars {
        return false;
    }
    if id.starts_with("tripo-") {
        return !matches!(
            id,
            "tripo-ai"
                | "tripo-api"
                | "tripo-docs"
                | "tripo-sdk"
                | "tripo-studio"
                | "tripo-generated"
        );
    }
    if let Some(rest) = id.strip_prefix("v2.").or_else(|| id.strip_prefix("v3.")) {
        return rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) && !rest.contains('.');
    }
    if let Some(rest) = id.strip_prefix("p1-").or_else(|| id.strip_prefix("p2-")) {
        return rest.bytes().next().is_some_and(|b| b.is_ascii_digit());
    }
    false
}

impl Spider for TripoSpider {
    fn name(&self) -> &str {
        "tripo"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            LLMS_TXT_URL.into(),
            MODELS_VERSIONS_MD_URL.into(),
            DEPRECATIONS_MD_URL.into(),
            STANDARD_MD_URL.into(),
            P_MD_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["/en/models/", "h35-model", "generation-text-to-model"],
                30,
            )
            .into_iter()
            .filter(|u| u.ends_with(".md"))
            .take(8)
            .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "tripo", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "tripo",
                res.url,
                &["tripo-", "p1-", "p2-"],
            ))
        {
            m.id = m.id.trim_end_matches('.').to_ascii_lowercase();
            if is_allowed_tripo_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Custom scan to catch Tripo version IDs (`v2.*`, `v3.*`, `p1-*`, `p2-*`)
        // that `looks_like_model_id` rejects as short or semver-like strings.
        for raw in res.body.split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | ':'
                )
        }) {
            let candidate = raw
                .trim_matches(|c: char| {
                    !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.'
                })
                .trim_end_matches('.')
                .to_ascii_lowercase();
            if is_allowed_tripo_id(&candidate) && seen.insert(candidate.clone()) {
                models.push(ScrapedModel {
                    id: candidate,
                    provider: "tripo".into(),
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

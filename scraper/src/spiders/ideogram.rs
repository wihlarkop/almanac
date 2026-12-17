use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

pub struct IdeogramSpider;

fn is_third_party(id: &str) -> bool {
    const THIRD_PARTY: &[&str] = &[
        "flux",
        "kling",
        "veo",
        "runway",
        "luma",
        "sora",
        "wan",
        "seedance",
        "openai",
        "alibaba",
        "bytedance",
    ];
    THIRD_PARTY.iter().any(|p| id.contains(p))
}

fn is_version_enum_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("v_") else {
        return false;
    };
    !rest.is_empty()
        && rest.len() <= 30
        && rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_allowed_ideogram_id(id: &str) -> bool {
    if is_third_party(id) || id.ends_with("-latest") || id.ends_with("-custom-model") {
        return false;
    }
    if is_version_enum_id(id) || id == "p-image-ideogram" {
        return true;
    }
    id.starts_with("ideogram-")
        && !matches!(
            id,
            "ideogram-api" | "ideogram-docs" | "ideogram-sdk" | "ideogram-ai" | "ideogram-cli"
        )
}

impl Spider for IdeogramSpider {
    fn name(&self) -> &str {
        "ideogram"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://developer.ideogram.ai/v2/ideogram-api/models.md".into(),
            "https://developer.ideogram.ai/v2/ideogram-api/deprecations.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "ideogram", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "ideogram",
                res.url,
                &["ideogram-", "p-image-ideogram"],
            ))
        {
            m.id = m.id.trim_end_matches('.').to_ascii_lowercase();
            if is_allowed_ideogram_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Custom scan for Ideogram API version enum IDs (e.g. V_2, V_2_TURBO, V_3)
        // which are shorter than `looks_like_model_id`'s 5-char floor.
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
            if is_allowed_ideogram_id(&candidate) && seen.insert(candidate.clone()) {
                models.push(ScrapedModel {
                    id: candidate,
                    provider: "ideogram".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

pub struct ViduSpider;

fn is_allowed_vidu_id(raw: &str) -> bool {
    if raw.len() < 5
        || raw.len() > 80
        || raw.bytes().any(|b| b.is_ascii_uppercase())
        || !raw
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_'))
        || !raw.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        || !raw
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        return false;
    }

    let valid_prefix = if let Some(rest) = raw.strip_prefix("viduq") {
        // Accept documented undelimited canonical Vidu IDs (`viduq1`, `viduq2`, `viduq3`, ...)
        // as well as delimited variants validated by `looks_like_model_id`.
        if rest.len() <= 2 && !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            true
        } else {
            rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) && looks_like_model_id(raw)
        }
    } else if let Some(rest) = raw.strip_prefix("vidu-") {
        rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) && looks_like_model_id(raw)
    } else {
        false
    };

    valid_prefix
        && !raw.ends_with("-latest")
        && !matches!(
            raw,
            "vidu-api" | "vidu-docs" | "vidu-sdk" | "vidu-platform" | "vidu-theme"
        )
}

impl Spider for ViduSpider {
    fn name(&self) -> &str {
        "vidu"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.vidu.com/docs/overview/model-map".into(),
            "https://platform.vidu.com/docs/api-reference/video-models/vidu-q3/text-to-video".into(),
            "https://platform.vidu.com/docs/api-reference/video-models/vidu-q4-preview/text-to-video"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for m in extract_model_ids(res.body, "vidu", res.url) {
            if is_allowed_vidu_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Next.js RSC stream embeds structured Markdown tables inside script text;
        // normalize escaped sequences and retain strictly lowercase canonical `viduq*`/`vidu-<digit>*` IDs.
        let normalized_body = res
            .body
            .replace("\\n", " ")
            .replace("\\t", " ")
            .replace("\\\"", "\"");
        for raw in normalized_body.split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '|' | '`'
                        | '"'
                        | '\''
                        | ','
                        | ';'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '<'
                        | '>'
                        | '/'
                        | '\\'
                )
        }) {
            let candidate = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if is_allowed_vidu_id(candidate) && seen.insert(candidate.to_string()) {
                models.push(ScrapedModel {
                    id: candidate.to_string(),
                    provider: "vidu".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

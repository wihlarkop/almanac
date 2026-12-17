use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://docs.leonardo.ai/llms.txt";

const FIRST_PARTY_PREFIXES: &[&str] = &[
    "phoenix-",
    "lucid-",
    "motion-",
    "kino-",
    "diffusion-",
    "vision-",
    "leonardo-",
    "albedo-",
];

pub struct LeonardoSpider;

fn is_third_party(s: &str) -> bool {
    const THIRD_PARTY: &[&str] = &[
        "flux",
        "kling",
        "veo",
        "luma",
        "sora",
        "wan",
        "seedance",
        "openai",
        "alibaba",
        "bytedance",
    ];
    THIRD_PARTY.iter().any(|p| s.contains(p))
}

fn normalize_leonardo_id(raw: &str) -> String {
    let lower = raw.trim_end_matches('.').to_ascii_lowercase();
    let trimmed = lower.strip_prefix("leonardo/").unwrap_or(&lower);
    match trimmed {
        "motion_2.0" => "motion-2.0".to_string(),
        "motion_2.0-fast" => "motion-2.0-fast".to_string(),
        _ => trimmed.to_string(),
    }
}

fn is_allowed_leonardo_id(id: &str) -> bool {
    let is_first_party = FIRST_PARTY_PREFIXES.iter().any(|p| id.starts_with(p));
    let is_noise = id.ends_with("-latest")
        || matches!(
            id,
            "leonardo-ai"
                | "leonardo-api"
                | "leonardo-docs"
                | "leonardo-sdk"
                | "leonardo-cloud"
                | "leonardoai-mcp"
        );
    is_first_party && !is_third_party(id) && !is_noise
}

impl Spider for LeonardoSpider {
    fn name(&self) -> &str {
        "leonardo"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == LLMS_TXT_URL {
            let mut candidates: Vec<String> = extract_llms_txt_follow_links(
                res.body,
                res.url,
                &[
                    "phoenix",
                    "lucid",
                    "motion-",
                    "kino",
                    "albedo",
                    "leonardo-",
                    "deprecations-changes",
                    "reference/getmodels",
                ],
                60,
            )
            .into_iter()
            .filter(|u| {
                let lower = u.to_ascii_lowercase();
                lower.ends_with(".md")
                    && !is_third_party(&lower)
                    && !lower.contains("gpt-image")
                    && !lower.contains("nano-banana")
                    && !lower.contains("seedream")
                    && !lower.contains("ideogram")
                    && !lower.contains("minimax")
                    && !lower.contains("hailuo")
                    && !lower.contains("krea")
                    && !lower.contains("meshy")
                    && !lower.contains("tripo")
                    && !lower.contains("rodin")
                    && !lower.contains("grok")
                    && !lower.contains("gemini")
                    && !lower.contains("mai-image")
                    && !lower.contains("happy-horse")
                    && !lower.contains("happy-wan")
            })
            .collect();
            // Prioritize canonical `/docs/` and `/reference/` pages ahead of `/recipes/`.
            candidates.sort_by_key(|u| if u.contains("/recipes/") { 1 } else { 0 });
            candidates.truncate(15);
            candidates
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "leonardo", res.url, FIRST_PARTY_PREFIXES)
            .into_iter()
            .chain(extract_model_ids(res.body, "leonardo", res.url))
        {
            m.id = normalize_leonardo_id(&m.id);
            if is_allowed_leonardo_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Catch `motion_2.0`, `motion_2.0-fast`, and `leonardo/lucid-motion` in sample payloads.
        for raw in res.body.split(|c: char| {
            c.is_whitespace() || matches!(c, '`' | '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']')
        }) {
            let candidate = normalize_leonardo_id(raw);
            if is_allowed_leonardo_id(&candidate) && seen.insert(candidate.clone()) {
                models.push(crate::model::ScrapedModel {
                    id: candidate,
                    provider: "leonardo".into(),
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

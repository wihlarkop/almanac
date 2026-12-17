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

fn is_allowed_leonardo_id(id: &str) -> bool {
    let is_first_party = FIRST_PARTY_PREFIXES.iter().any(|p| id.starts_with(p));
    let is_noise = id.ends_with("-latest")
        || matches!(
            id,
            "leonardo-ai" | "leonardo-api" | "leonardo-docs" | "leonardo-sdk" | "leonardo-cloud"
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
            extract_llms_txt_follow_links(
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
                40,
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
            .take(15)
            .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "leonardo", res.url, FIRST_PARTY_PREFIXES)
            .into_iter()
            .chain(extract_model_ids(res.body, "leonardo", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_leonardo_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

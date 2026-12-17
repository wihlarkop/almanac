use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_llms_txt_follow_links, extract_markdown_models};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://developers.heygen.com/llms.txt";

const ALLOWED_PREFIXES: &[&str] = &[
    "heygen-video-",
    "heygen-avatar-",
    "heygen-voice-",
    "heygen-image-",
    "heygen-decision-",
    "avatar-",
];

const FOLLOW_PATHS: &[&str] = &[
    "/docs/models.md",
    "/docs/models/",
    "/docs/avatar-iii.md",
    "/docs/avatar-iv.md",
    "/docs/avatar-v.md",
];

pub struct HeyGenSpider;

fn normalize_heygen_id(raw: &str) -> String {
    let id = raw.trim_end_matches('.').to_ascii_lowercase();
    match id.as_str() {
        "avatar_iii" => "avatar-3".to_string(),
        "avatar_iv" => "avatar-4".to_string(),
        "avatar_v" => "avatar-5".to_string(),
        _ => id,
    }
}

fn is_allowed_heygen_id(id: &str) -> bool {
    if id.starts_with("heygen-1fa") {
        return false;
    }
    ALLOWED_PREFIXES.iter().any(|p| id.starts_with(p))
        && !id.ends_with("-latest")
        && !matches!(
            id,
            "avatar-id"
                | "avatar-ids"
                | "avatar-url"
                | "avatar-urls"
                | "avatar-type"
                | "avatar-style"
                | "avatar-group"
                | "avatar-groups"
                | "avatar-list"
                | "avatar-status"
                | "avatar-details"
                | "avatar-preview"
                | "avatar-name"
                | "avatar-video"
                | "avatar-look"
                | "avatar-looks"
                | "avatar-consent"
                | "avatar-from-video"
        )
}

impl Spider for HeyGenSpider {
    fn name(&self) -> &str {
        "heygen"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(res.body, res.url, FOLLOW_PATHS, 40)
                .into_iter()
                .filter(|u| u.ends_with(".md") && !u.contains("/docs/models/decision/"))
                .take(12)
                .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "heygen", res.url, ALLOWED_PREFIXES) {
            m.id = normalize_heygen_id(&m.id);
            if is_allowed_heygen_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Catch engine.type tokens (`avatar_iii`, `avatar_iv`, `avatar_v`) written with underscores.
        for token in ["avatar_iii", "avatar_iv", "avatar_v"] {
            if res.body.contains(token) {
                let id = normalize_heygen_id(token);
                if seen.insert(id.clone()) {
                    models.push(ScrapedModel {
                        id,
                        provider: "heygen".into(),
                        source_url: res.url.into(),
                        ..Default::default()
                    });
                }
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

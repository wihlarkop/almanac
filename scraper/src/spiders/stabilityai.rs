use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const PLATFORM_LLMS_TXT_URL: &str = "https://platform.stability.ai/llms.txt";
const DOCS_LLMS_TXT_URL: &str = "https://docs.stability.ai/llms.txt";
const RELEASE_NOTES_URL: &str = "https://docs.stability.ai/release-notes.md";
const HF_API_URL: &str =
    "https://huggingface.co/api/models?author=stabilityai&sort=lastModified&direction=-1&limit=100";

const ALLOWED_PREFIXES: &[&str] = &[
    "sd3",
    "stable-diffusion-",
    "stable-image-",
    "stable-audio-",
    "stable-fast-3d",
    "stable-point-aware-3d",
    "stable-video-",
    "stable-zero123",
    "sv3d",
    "sv4d",
];

pub struct StabilityAiSpider;

fn is_allowed_stability_id(id: &str) -> bool {
    (ALLOWED_PREFIXES.iter().any(|p| id.starts_with(p))
        && !id.ends_with("-latest")
        && id != "stable-diffusion-3-5")
        || matches!(id, "stable-audio-2" | "stable-audio-2.5" | "stable-audio-3")
}

impl Spider for StabilityAiSpider {
    fn name(&self) -> &str {
        "stabilityai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            PLATFORM_LLMS_TXT_URL.into(),
            DOCS_LLMS_TXT_URL.into(),
            RELEASE_NOTES_URL.into(),
            HF_API_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == HF_API_URL {
            return Ok(SpiderOutput::new().items(extract_hf_models(
                res.body,
                "stabilityai",
                &["stabilityai/"],
                &[
                    "stable-diffusion-",
                    "sd3",
                    "stable-audio-",
                    "stable-video-",
                    "stable-image-",
                    "stable-fast-3d",
                    "stable-zero123",
                    "sv3d",
                    "sv4d",
                ],
            )?));
        }

        let follow_urls = if res.url == PLATFORM_LLMS_TXT_URL || res.url == DOCS_LLMS_TXT_URL {
            extract_llms_txt_follow_links(
                res.body,
                res.url,
                &[
                    "stable-audio",
                    "sd3",
                    "stable-image",
                    "stable-video",
                    "stable-diffusion",
                    "3d",
                ],
                30,
            )
            .into_iter()
            .filter(|u| u.ends_with(".md"))
            .take(10)
            .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "stabilityai", res.url, ALLOWED_PREFIXES)
            .into_iter()
            .chain(extract_model_ids(res.body, "stabilityai", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_stability_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

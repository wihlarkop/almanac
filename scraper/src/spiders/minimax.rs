use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const MINIMAX_PREFIXES: &[&str] = &["minimax-", "speech-", "music-", "hailuo-", "image-"];

pub struct MiniMaxSpider;

impl Spider for MiniMaxSpider {
    fn name(&self) -> &str {
        "minimax"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=MiniMaxAI&sort=lastModified&direction=-1&limit=100".into(),
            "https://platform.minimax.io/docs/guides/models-intro.md".into(),
            "https://platform.minimax.io/docs/guides/text-models-matrix.md".into(),
            "https://platform.minimax.io/docs/pricing/overview.md".into(),
            "https://platform.minimax.io/docs/faq/models.md".into(),
            "https://platform.minimax.io/docs/llms.txt".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let disallowed = disallowed_hf_slugs(res.body);
            let mut models =
                extract_hf_models(res.body, "minimax", &["MiniMaxAI/"], MINIMAX_PREFIXES)?;
            models.retain(|m| is_allowed_minimax_id(&m.id) && !disallowed.contains(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url.ends_with("/llms.txt") {
            // Follow curated model/pricing/release-notes markdown docs only; do not extract prose
            // capability/endpoint headings from llms.txt itself.
            let follow_urls = select_model_doc_links(extract_llms_txt_follow_links(
                res.body,
                res.url,
                &[".md"],
                200,
            ));
            return Ok(SpiderOutput {
                items: Vec::new(),
                follow_urls,
            });
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "minimax", res.url, MINIMAX_PREFIXES)
        } else {
            extract_model_ids(res.body, "minimax", res.url)
        };
        models.retain(|m| is_allowed_minimax_id(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn select_model_doc_links(links: Vec<String>) -> Vec<String> {
    const MODEL_DOC_PATHS: &[&str] = &[
        "/guides/models-intro.md",
        "/guides/text-models-matrix.md",
        "/pricing/overview.md",
        "/faq/models.md",
        "/release-notes/models.md",
    ];
    links
        .into_iter()
        .filter(|url| MODEL_DOC_PATHS.iter().any(|path| url.ends_with(path)))
        .collect()
}

fn is_allowed_minimax_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if !MINIMAX_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return false;
    }
    if lower.ends_with("-latest") || lower.ends_with("-base") || lower.ends_with("-free") {
        return false;
    }
    // Reject capability/task/API-endpoint/blog/partner-routing slugs that share model prefixes.
    const BLOCKED_EXACT: &[&str] = &[
        "image-to-image",
        "image-to-video",
        "image-generation",
        "image-edit",
        "speech-to-text",
        "speech-voice-clone",
        "speech-synthesis",
        "music-generation",
        "music-cover",
        "music-cover-preprocess",
        "hailuo-video",
        "minimax-api-docs",
        "minimax-code",
        "minimax-cli",
        "minimax-h3-context-ir",
        "minimax-h3-regeneration",
        "minimax-h3-mg",
        "minimax-h3-nc",
        "minimax-h3-rh",
        "minimax-h3-image-pe",
    ];
    if BLOCKED_EXACT.contains(&lower.as_str()) {
        return false;
    }
    if lower.starts_with("speech-t2a-")
        || lower.starts_with("image-generation-")
        || lower.starts_with("minimax-m2-")
        || lower.starts_with("minimax-api-")
    {
        return false;
    }
    true
}

fn disallowed_hf_slugs(body: &str) -> HashSet<String> {
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(body) else {
        return HashSet::new();
    };
    let mut disallowed = HashSet::new();
    for entry in entries {
        let Some(raw_id) = entry["id"].as_str().or_else(|| entry["modelId"].as_str()) else {
            continue;
        };
        let Some(slug) = raw_id.strip_prefix("MiniMaxAI/") else {
            continue;
        };
        let Some(tags) = entry["tags"].as_array() else {
            continue;
        };
        let has_third_party_base = tags.iter().filter_map(|t| t.as_str()).any(|tag| {
            let Some(rest) = tag.strip_prefix("base_model:") else {
                return false;
            };
            let base = rest.rsplit_once(':').map_or(rest, |(_, b)| b);
            !base.to_ascii_lowercase().starts_with("minimaxai/")
        });
        if has_third_party_base {
            disallowed.insert(slug.to_ascii_lowercase());
        }
    }
    disallowed
}

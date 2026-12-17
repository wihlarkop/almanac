use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const MINIMAX_PREFIXES: &[&str] = &["minimax-", "speech-", "music-", "hailuo-", "image-"];

pub struct MiniMaxSpider;

impl Spider for MiniMaxSpider {
    fn name(&self) -> &str {
        "minimax"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://platform.minimax.io/docs/llms.txt".into(),
            "https://platform.minimax.io/docs".into(),
            "https://platform.minimax.io/docs/guides/pricing".into(),
            "https://huggingface.co/api/models?author=MiniMaxAI&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "minimax", &["MiniMaxAI/"], MINIMAX_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url.ends_with("/llms.txt") {
            let mut items = extract_markdown_models(res.body, "minimax", res.url, MINIMAX_PREFIXES);
            items.retain(|m| !m.id.ends_with("-latest"));
            let follow_urls = prioritize_md_links(
                extract_llms_txt_follow_links(res.body, res.url, &[".md"], 100),
                &[
                    "model", "pricing", "speech", "music", "hailuo", "image", "text", "video",
                    "guide",
                ],
                15,
            );
            return Ok(SpiderOutput { items, follow_urls });
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "minimax", res.url, MINIMAX_PREFIXES)
        } else {
            extract_model_ids(res.body, "minimax", res.url)
        };
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            MINIMAX_PREFIXES.iter().any(|p| lower.starts_with(p)) && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

fn prioritize_md_links(links: Vec<String>, keywords: &[&str], limit: usize) -> Vec<String> {
    let mut prioritized = Vec::new();
    let mut rest = Vec::new();
    for url in links {
        if url.ends_with("/llms.txt") {
            continue;
        }
        let lower = url.to_ascii_lowercase();
        if keywords.iter().any(|kw| lower.contains(kw)) {
            prioritized.push(url);
        } else {
            rest.push(url);
        }
    }
    prioritized.extend(rest);
    prioritized.truncate(limit);
    prioritized
}

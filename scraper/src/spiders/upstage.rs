use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const UPSTAGE_PREFIXES: &[&str] = &["solar-", "document-", "information-extract", "syn-"];

pub struct UpstageSpider;

impl Spider for UpstageSpider {
    fn name(&self) -> &str {
        "upstage"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://console.upstage.ai/llms.txt".into(),
            "https://console.upstage.ai/docs/models".into(),
            "https://developers.upstage.ai/docs/apis/model-overview".into(),
            "https://huggingface.co/api/models?author=upstage&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "upstage", &["upstage/"], UPSTAGE_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url.ends_with("/llms.txt") {
            let mut items = extract_markdown_models(res.body, "upstage", res.url, UPSTAGE_PREFIXES);
            items.retain(|m| !m.id.ends_with("-latest"));
            let follow_urls = prioritize_md_links(
                extract_llms_txt_follow_links(res.body, res.url, &[".md"], 100),
                &["model", "solar", "document", "information", "syn", "docs"],
                15,
            );
            return Ok(SpiderOutput { items, follow_urls });
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "upstage", res.url, UPSTAGE_PREFIXES)
        } else {
            extract_model_ids(res.body, "upstage", res.url)
        };
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            UPSTAGE_PREFIXES.iter().any(|p| lower.starts_with(p)) && !lower.ends_with("-latest")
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

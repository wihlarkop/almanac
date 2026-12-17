use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const ZAI_HF_PREFIXES: &[&str] = &["glm-", "cogview", "cogvideo", "charglm"];
const ZAI_DOC_PREFIXES: &[&str] = &["glm-", "cogview-", "cogvideox-", "cogvideo-", "charglm-"];

pub struct ZaiSpider;

impl Spider for ZaiSpider {
    fn name(&self) -> &str {
        "zai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.z.ai/llms.txt".into(),
            "https://docs.z.ai/".into(),
            "https://docs.z.ai/guides/overview/pricing.md".into(),
            "https://huggingface.co/api/models?author=zai-org&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "zai", &["zai-org/"], ZAI_HF_PREFIXES)?;
            models.retain(|m| is_allowed_zai_id(&m.id, ZAI_HF_PREFIXES));
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url.ends_with("/llms.txt") {
            let mut items = extract_markdown_models(res.body, "zai", res.url, ZAI_DOC_PREFIXES);
            items.retain(|m| is_allowed_zai_id(&m.id, ZAI_DOC_PREFIXES));
            let follow_urls = prioritize_md_links(
                extract_llms_txt_follow_links(res.body, res.url, &[".md"], 100),
                &[
                    "model", "glm", "cogview", "cogvideo", "pricing", "guide", "overview",
                ],
                12,
            );
            return Ok(SpiderOutput { items, follow_urls });
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "zai", res.url, ZAI_DOC_PREFIXES)
        } else {
            extract_model_ids(res.body, "zai", res.url)
        };
        models.retain(|m| is_allowed_zai_id(&m.id, ZAI_DOC_PREFIXES));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_zai_id(id: &str, prefixes: &[&str]) -> bool {
    let lower = id.to_ascii_lowercase();
    prefixes.iter().any(|p| lower.starts_with(p))
        && !lower.ends_with("-latest")
        && !lower.ends_with("-base")
        && !lower.ends_with("-base-0414")
        && !lower.ends_with("-powered")
        && !lower.ends_with("-sat")
        && lower != "glm-legal"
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

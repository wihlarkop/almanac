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
            "https://console.upstage.ai/docs/models.md".into(),
            "https://console.upstage.ai/docs/models/history.md".into(),
            "https://huggingface.co/api/models?author=upstage&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "upstage", &["upstage/"], UPSTAGE_PREFIXES)?;
            models.retain(|m| is_allowed_upstage_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        if res.url.ends_with("/llms.txt") {
            // Follow dedicated /docs/models/*.md pages only; avoid extracting doc headings from llms.txt.
            let follow_urls =
                extract_llms_txt_follow_links(res.body, res.url, &["/docs/models/"], 20)
                    .into_iter()
                    .filter(|url| url.ends_with(".md") && !url.ends_with("/llms.txt"))
                    .collect();
            return Ok(SpiderOutput {
                items: Vec::new(),
                follow_urls,
            });
        }

        let mut models = if res.url.ends_with(".md") || res.url.contains(".md?") {
            extract_markdown_models(res.body, "upstage", res.url, UPSTAGE_PREFIXES)
        } else {
            extract_model_ids(res.body, "upstage", res.url)
        };
        models.retain(|m| is_allowed_upstage_id(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_upstage_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if !UPSTAGE_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return false;
    }
    if lower.ends_with("-latest")
        || lower.ends_with("-16bit")
        || lower.ends_with("-8bit")
        || lower.ends_with("-pretrained")
    {
        return false;
    }
    !matches!(
        lower.as_str(),
        "document-based"
            | "document-ai"
            | "document-chat"
            | "document-classification"
            | "document-parsing"
            | "document-processing"
            | "document-split"
            | "information-extraction"
            | "solar-based"
            | "solar-llm"
            | "solar-models"
    )
}

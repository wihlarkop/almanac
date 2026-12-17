use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

const NOUS_PREFIXES: &[&str] = &[
    "hermes-",
    "deephermes-",
    "nous-hermes-",
    "nouscoder-",
    "nomos-",
    "arete-",
];

pub struct NousResearchSpider;

impl Spider for NousResearchSpider {
    fn name(&self) -> &str {
        "nousresearch"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=NousResearch&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://huggingface.co/api/models?author=NousResearch&sort=downloads&direction=-1&limit=100"
                .into(),
            "https://nousresearch.com/hermes.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = crate::spiders::hf::extract_hf_models(
                res.body,
                "nousresearch",
                &["NousResearch/"],
                NOUS_PREFIXES,
            )?;
            models.retain(|m| is_canonical_nous_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        Ok(SpiderOutput::new().items(extract_nous_hf_links(res.body, res.url)))
    }
}

fn is_canonical_nous_id(id: &str) -> bool {
    !id.ends_with("-centralized") && !id.ends_with("-atropos") && !id.ends_with("-gguf")
}

fn extract_nous_hf_links(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    const PREFIX: &str = "https://huggingface.co/NousResearch/";
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut rest = body;
    while let Some(idx) = rest.find(PREFIX) {
        let after = &rest[idx + PREFIX.len()..];
        let slug_raw: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .collect();
        rest = &after[slug_raw.len()..];
        let id = slug_raw.to_ascii_lowercase();
        if !id.is_empty()
            && NOUS_PREFIXES.iter().any(|p| id.starts_with(p))
            && is_canonical_nous_id(&id)
            && seen.insert(id.clone())
        {
            models.push(ScrapedModel {
                id,
                provider: "nousresearch".into(),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }
    models
}

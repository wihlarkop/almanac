use anyhow::Result;
use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, looks_like_model_id};

const DECISION_MODELS_MD_URL: &str = "https://docs.liquid.ai/lfm/models/decision-models.md";
const COMPLETE_LIBRARY_MD_URL: &str = "https://docs.liquid.ai/lfm/models/complete-library.md";
const D1_DOCS_MD_URL: &str = "https://docs.liquid.ai/lfm/models/d1.md";
const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=LiquidAI&sort=lastModified&direction=-1&limit=100";

const LIQUID_PREFIXES: &[&str] = &["d1.", "d1-", "lfm"];

pub struct LiquidSpider;

fn is_liquid_model_id(id: &str) -> bool {
    let has_doc_suffix = [
        "-latest",
        "-features",
        "-feature",
        "-overview",
        "-guide",
        "-docs",
        "-doc",
        "-pricing",
        "-capabilities",
        "-capability",
        "-examples",
        "-example",
        "-comparison",
        "-deprecations",
        "-benchmarks",
        "-benchmark",
        "-release",
        "-license",
        "-notes",
        "-skills",
        "-skill",
        "-models",
    ]
    .iter()
    .any(|suffix| id.ends_with(suffix));

    LIQUID_PREFIXES.iter().any(|p| id.starts_with(p))
        && looks_like_model_id(id)
        && !id.contains("-and-")
        && !has_doc_suffix
}

impl Spider for LiquidSpider {
    fn name(&self) -> &str {
        "liquid"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            DECISION_MODELS_MD_URL.into(),
            D1_DOCS_MD_URL.into(),
            COMPLETE_LIBRARY_MD_URL.into(),
            HF_MODELS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            return Ok(
                SpiderOutput::new().items(crate::spiders::hf::extract_hf_models(
                    res.body,
                    "liquid",
                    &["LiquidAI/"],
                    LIQUID_PREFIXES,
                )?),
            );
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for m in extract_markdown_models(res.body, "liquid", res.url, LIQUID_PREFIXES) {
            if is_liquid_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }
        // Extract explicit card link labels like `[d1.3-ultra](https://docs.liquid.ai/lfm/models/d1#models)`.
        let mut rest = res.body;
        while let Some(open) = rest.find('[') {
            let after = &rest[open + 1..];
            let Some(close) = after.find("](") else {
                break;
            };
            let label = after[..close].trim().to_ascii_lowercase();
            rest = &after[close + 2..];
            if is_liquid_model_id(&label) && seen.insert(label.clone()) {
                items.push(ScrapedModel {
                    id: label,
                    provider: "liquid".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(items))
    }
}

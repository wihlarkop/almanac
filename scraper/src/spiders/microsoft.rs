use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const MICROSOFT_PREFIXES: &[&str] = &[
    "phi-",
    "mai-",
    "trellis-",
    "florence-",
    "orca-",
    "kosmos-",
    "fara-",
    "microsoft-decision-",
];

pub struct MicrosoftSpider;

impl Spider for MicrosoftSpider {
    fn name(&self) -> &str {
        "microsoft"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://learn.microsoft.com/en-us/azure/foundry/foundry-models/concepts/models-sold-directly-by-azure-region-availability".into(),
            "https://azure.microsoft.com/en-us/pricing/details/ai-foundry-models/microsoft/".into(),
            "https://huggingface.co/api/models?author=microsoft&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = if res.url.starts_with("https://huggingface.co/api/models") {
            extract_hf_models(res.body, "microsoft", &["microsoft/"], MICROSOFT_PREFIXES)?
        } else {
            extract_model_ids(res.body, "microsoft", res.url)
        };
        models.retain(|m| is_microsoft_first_party(&m.id));
        Ok(SpiderOutput::new().items(models))
    }
}

fn is_microsoft_first_party(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    // Reject non-first-party hosted/distilled entries such as MAI-DS-R1.
    if lower == "mai-ds-r1" || lower.starts_with("mai-ds-r1-") || lower.ends_with("-latest") {
        return false;
    }
    MICROSOFT_PREFIXES.iter().any(|p| lower.starts_with(p))
}

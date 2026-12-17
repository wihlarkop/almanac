use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct MicrosoftSpider;

impl Spider for MicrosoftSpider {
    fn name(&self) -> &str {
        "microsoft"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://learn.microsoft.com/en-us/azure/foundry/foundry-models/concepts/models-sold-directly-by-azure-region-availability".into(),
            "https://azure.microsoft.com/en-us/pricing/details/ai-foundry-models/microsoft/".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "microsoft", res.url);
        // Microsoft-developed models only: phi-*, mai-*, trellis-*, microsoft-decision-*
        // Reject third-party models hosted on Azure Foundry (e.g. gpt-*, MAI-DS-R1).
        models.retain(|m| {
            let lower = m.id.to_lowercase();
            lower.starts_with("phi-")
                || (lower.starts_with("mai-") && lower != "mai-ds-r1")
                || lower.starts_with("trellis-")
                || lower.starts_with("microsoft-decision-")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

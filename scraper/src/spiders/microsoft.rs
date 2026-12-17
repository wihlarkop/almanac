use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};

const MICROSOFT_PREFIXES: &[&str] = &[
    "phi-",
    "mai-",
    "trellis-",
    "trellis.",
    "florence-",
    "orca-",
    "kosmos-",
    "fara-",
    "fara1.",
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
            "https://learn.microsoft.com/en-us/azure/foundry/foundry-models/concepts/models-sold-directly-by-azure".into(),
            "https://azure.microsoft.com/en-us/pricing/details/ai-foundry-models/microsoft/".into(),
            "https://huggingface.co/api/models?author=microsoft&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=microsoft&search=Phi-&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=microsoft&search=TRELLIS&sort=lastModified&direction=-1&limit=50".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        if res.url.starts_with("https://huggingface.co/api/models") {
            for mut m in
                extract_hf_models(res.body, "microsoft", &["microsoft/"], MICROSOFT_PREFIXES)?
            {
                m.id = normalize_microsoft_id(&m.id);
                if is_microsoft_first_party(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
            return Ok(SpiderOutput::new().items(models));
        }

        for mut m in extract_model_ids(res.body, "microsoft", res.url) {
            m.id = normalize_microsoft_id(&m.id);
            if is_microsoft_first_party(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Azure Foundry availability tables and Microsoft pricing tables list first-party
        // models (`Phi-4*`, `MAI-*`, `Microsoft-Decision-1*`) in <td>/<th>/headings rather than <code>.
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("td, th, h2, h3, h4, li, a") {
            for el in doc.select(&sel) {
                let text = el.text().collect::<Vec<_>>().join(" ");
                collect_microsoft_tokens(&text, res.url, &mut seen, &mut models);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn normalize_microsoft_id(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("trellis.") {
        format!("trellis-{rest}")
    } else {
        lower
    }
}

fn is_microsoft_first_party(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    // Reject non-first-party hosted/distilled entries such as MAI-DS-R1 and generic family headings.
    if lower == "mai-ds-r1"
        || lower.starts_with("mai-ds-r1-")
        || lower == "phi-3"
        || lower.ends_with("-latest")
        || !lower.chars().any(|c| c.is_ascii_digit())
    {
        return false;
    }
    MICROSOFT_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn collect_microsoft_tokens(
    input: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
    models: &mut Vec<ScrapedModel>,
) {
    for raw in input.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | '/' | '`'
            )
    }) {
        let cleaned = raw
            .trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '.'))
            .trim_end_matches('.');
        let normalized = normalize_microsoft_id(cleaned);
        if looks_like_model_id(&normalized)
            && is_microsoft_first_party(&normalized)
            && seen.insert(normalized.clone())
        {
            models.push(ScrapedModel {
                id: normalized,
                provider: "microsoft".into(),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
    }
}

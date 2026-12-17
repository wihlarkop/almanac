use crate::model::ScrapedModel;
use crate::pricing::first_per_million_token_price;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_markdown_models;
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://dev.hume.ai/audio-decisions/llms.txt";
const OVERVIEW_MD_URL: &str = "https://dev.hume.ai/audio-decisions/docs/overview.md";
const BILLING_MD_URL: &str = "https://dev.hume.ai/audio-decisions/docs/billing.md";
const RETIRED_VOICE_MD_URL: &str = "https://dev.hume.ai/home/support/retired-voice-apis.md";

const TOKEN_RATE_RANGE: std::ops::RangeInclusive<f64> = 0.01..=100.0;

pub struct HumeSpider;

fn normalize_hume_id(id: &str) -> Option<String> {
    let trimmed = id.trim_end_matches('.').to_ascii_lowercase();
    let normalized = if let Some(rest) = trimmed.strip_prefix("evi-") {
        if rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            format!("hume-evi-{rest}")
        } else {
            return None;
        }
    } else if trimmed.starts_with("hume-evi-") || trimmed.starts_with("octave-tts-") {
        trimmed
    } else {
        return None;
    };

    if normalized.ends_with("-latest")
        || matches!(normalized.as_str(), "hume-evi-api" | "hume-evi-docs")
    {
        return None;
    }

    Some(normalized)
}

impl Spider for HumeSpider {
    fn name(&self) -> &str {
        "hume"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            LLMS_TXT_URL.into(),
            OVERVIEW_MD_URL.into(),
            BILLING_MD_URL.into(),
            RETIRED_VOICE_MD_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        // Emit `audio-decisions` solely from `billing.md` so priced and unpriced
        // duplicates never conflict across pages in `diff.rs`.
        if res.url == BILLING_MD_URL {
            let input_price = first_per_million_token_price(res.body, &TOKEN_RATE_RANGE);
            if seen.insert("audio-decisions".to_string()) {
                models.push(ScrapedModel {
                    id: "audio-decisions".into(),
                    provider: "hume".into(),
                    input_price,
                    price_currency: input_price.map(|_| "USD".into()),
                    price_unit: input_price.map(|_| "per_million_tokens".into()),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        for mut m in extract_markdown_models(
            res.body,
            "hume",
            res.url,
            &["hume-evi-", "octave-tts-", "evi-"],
        ) {
            if let Some(id) = normalize_hume_id(&m.id)
                && seen.insert(id.clone())
            {
                m.id = id;
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

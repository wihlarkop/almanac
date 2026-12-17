use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

pub struct CartesiaSpider;

fn is_allowed_cartesia_id(id: &str) -> bool {
    let family_ok = id.starts_with("sonic-") || id.starts_with("ink-");
    if !family_ok || id.ends_with("-latest") || id.contains("yyyy-mm-dd") {
        return false;
    }
    !matches!(
        id,
        "sonic-3-to-sonic-3-5"
            | "sonic-2-best-practices"
            | "ink-whisper-api"
            | "sonic-api"
            | "ink-api"
    )
}

impl Spider for CartesiaSpider {
    fn name(&self) -> &str {
        "cartesia"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.cartesia.ai/build-with-cartesia/tts-models/latest.md".into(),
            "https://docs.cartesia.ai/build-with-cartesia/tts-models/older-models.md".into(),
            "https://docs.cartesia.ai/build-with-cartesia/tts-models/api-changes.md".into(),
            "https://docs.cartesia.ai/build-with-cartesia/stt/latest.md".into(),
            "https://docs.cartesia.ai/build-with-cartesia/stt/older-models.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "cartesia", res.url, &["sonic-", "ink-"])
            .into_iter()
            .chain(extract_model_ids(res.body, "cartesia", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_cartesia_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

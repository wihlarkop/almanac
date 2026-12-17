use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct ElevenLabsSpider;

impl Spider for ElevenLabsSpider {
    fn name(&self) -> &str {
        "elevenlabs"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://elevenlabs.io/docs/models".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "elevenlabs", res.url);
        // Normalize underscore variants (e.g. eleven_v4, scribe_v3, music_v2_5)
        // to hyphenated catalog IDs and retain ElevenLabs speech/STT/music families.
        let mut seen = std::collections::HashSet::new();
        let mut normalized = Vec::with_capacity(models.len());
        for mut m in models.drain(..) {
            m.id = m.id.replace('_', "-");
            if (m.id.starts_with("eleven-")
                || m.id.starts_with("scribe-")
                || m.id.starts_with("music-"))
                && seen.insert(m.id.clone())
            {
                normalized.push(m);
            }
        }
        Ok(SpiderOutput::new().items(normalized))
    }
}

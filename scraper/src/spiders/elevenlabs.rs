use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;

pub struct ElevenLabsSpider;

impl Spider for ElevenLabsSpider {
    fn name(&self) -> &str {
        "elevenlabs"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://elevenlabs.io/docs/overview/models.md".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let raw_models = extract_markdown_models(
            res.body,
            "elevenlabs",
            res.url,
            &[
                "eleven_",
                "eleven-",
                "elevenlabs_",
                "elevenlabs-",
                "scribe_",
                "scribe-",
                "music_",
                "music-",
            ],
        )
        .into_iter()
        .chain(extract_model_ids(res.body, "elevenlabs", res.url));
        // Normalize underscore variants (e.g. eleven_v4, scribe_v3, music_v2_5)
        // to hyphenated catalog IDs and retain ElevenLabs speech/STT/music families.
        let mut seen = std::collections::HashSet::new();
        let mut normalized = Vec::new();
        for mut m in raw_models {
            m.id = m.id.trim_end_matches('.').replace('_', "-");
            let is_first_party = m.id.starts_with("eleven-")
                || m.id.starts_with("elevenlabs-music-")
                || m.id.starts_with("scribe-")
                || m.id.starts_with("music-");
            let is_noise = m.id.ends_with("-latest")
                || matches!(
                    m.id.as_str(),
                    "eleven-labs"
                        | "eleven-api"
                        | "eleven-docs"
                        | "eleven-sdk"
                        | "eleven-status"
                        | "eleven-agents"
                        | "eleven-ai"
                        | "eleven-creative"
                        | "eleven-music"
                        | "eleven-realtime"
                        | "music-generation"
                        | "music-prompt"
                        | "music-api"
                        | "scribe-api"
                        | "scribe-transcription"
                );
            if is_first_party && !is_noise && seen.insert(m.id.clone()) {
                normalized.push(m);
            }
        }
        Ok(SpiderOutput::new().items(normalized))
    }
}

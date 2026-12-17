use anyhow::Result;
use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct KyutaiSpider;

fn normalize_kyutai_hf_slug(slug: &str) -> Option<String> {
    let lower = slug.to_ascii_lowercase();
    let is_audio_family = lower.starts_with("stt-")
        || lower.starts_with("tts-")
        || lower.starts_with("hibiki-")
        || lower.starts_with("moshik")
        || lower == "pocket-tts";
    if !is_audio_family {
        return None;
    }
    if lower.contains("-artifacts")
        || lower.contains("-rag-")
        || lower.contains("-rl-seamless")
        || lower.contains("-vis-")
        || lower.contains("without-voice-cloning")
    {
        return None;
    }
    // Kyutai publishes Hibiki/Moshi/STT/TTS weights only under runtime-packaging suffixes
    // (e.g. `hibiki-2b-pytorch-bf16`, `stt-1b-en_fr-candle`); strip packaging and map `_` -> `-`.
    let mut base = lower.as_str();
    for suffix in [
        "-pytorch-bf16",
        "-pytorch-q8",
        "-candle-bf16",
        "-candle-q8",
        "-mlx-bf16",
        "-mlx-q4",
        "-mlx-q8",
        "-rs-bf16",
        "-rs-q8",
        "-rs-q6k",
        "-trfs",
        "-candle",
        "-mlx",
        "-public",
    ] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped;
            break;
        }
    }
    let normalized = base.replace('_', "-");
    if normalized.is_empty() || normalized == "tts-voices" {
        return None;
    }
    Some(normalized)
}

impl Spider for KyutaiSpider {
    fn name(&self) -> &str {
        "kyutai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=kyutai&sort=lastModified&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let entries: Vec<serde_json::Value> = serde_json::from_str(res.body)?;
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for entry in entries {
            let Some(raw_id) = entry["id"].as_str().or_else(|| entry["modelId"].as_str()) else {
                continue;
            };
            let Some(slug) = raw_id.strip_prefix("kyutai/") else {
                continue;
            };
            let Some(id) = normalize_kyutai_hf_slug(slug) else {
                continue;
            };
            if seen.insert(id.clone()) {
                models.push(ScrapedModel {
                    id,
                    provider: "kyutai".into(),
                    source_url: format!("https://huggingface.co/{raw_id}"),
                    ..Default::default()
                });
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

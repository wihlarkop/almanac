use anyhow::Result;
use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_markdown_models;

pub struct FishAudioSpider;

fn is_allowed_fishaudio_doc_id(id: &str) -> bool {
    if id.ends_with("-latest")
        || id.ends_with("-api")
        || id.ends_with("-docs")
        || id.ends_with("-page")
    {
        return false;
    }
    id.starts_with("s3-")
        || id.starts_with("s2.")
        || id.starts_with("s2-")
        || id.starts_with("drama-")
        || id.starts_with("live-")
        || id.starts_with("realtime-")
        || id.starts_with("transcribe-")
        || id.starts_with("voice-design-")
        || id.starts_with("speech-")
        || id.starts_with("fish-speech-")
        || id.starts_with("openaudio-")
}

impl Spider for FishAudioSpider {
    fn name(&self) -> &str {
        "fishaudio"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=fishaudio&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://docs.fish.audio/developer-guide/models-pricing/models-overview.md".into(),
            "https://docs.fish.audio/developer-guide/models-pricing/deprecations.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.contains("huggingface.co") {
            let mut models = crate::spiders::hf::extract_hf_models(
                res.body,
                "fishaudio",
                &["fishaudio/"],
                &["fish-speech", "openaudio-", "s1-", "s2-", "drama-"],
            )?;
            // HF repo `fishaudio/s1-mini` corresponds to catalog ID `openaudio-s1-mini`.
            for m in &mut models {
                if m.id == "s1-mini" {
                    m.id = "openaudio-s1-mini".to_string();
                }
            }
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(
            res.body,
            "fishaudio",
            res.url,
            &[
                "s3-",
                "s2.",
                "s2-",
                "drama-",
                "live-",
                "realtime-",
                "transcribe-",
                "voice-design-",
                "speech-",
                "fish-speech-",
                "openaudio-",
            ],
        ) {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_fishaudio_doc_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
        if res.body.contains("`s1`") && seen.insert("s1".to_string()) {
            models.push(ScrapedModel {
                id: "s1".into(),
                provider: "fishaudio".into(),
                source_url: res.url.into(),
                ..Default::default()
            });
        }
        Ok(SpiderOutput::new().items(models))
    }
}

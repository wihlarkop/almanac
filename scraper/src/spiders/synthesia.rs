use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_markdown_models;
use anyhow::Result;
use std::collections::HashSet;

pub struct SynthesiaSpider;

fn is_allowed_synthesia_id(id: &str) -> bool {
    let rest = id
        .strip_prefix("express-")
        .or_else(|| id.strip_prefix("synthesia-"));
    let Some(rest) = rest else {
        return false;
    };
    !id.ends_with("-latest")
        && rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}

impl Spider for SynthesiaSpider {
    fn name(&self) -> &str {
        "synthesia"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.synthesia.io/llms.txt".into(),
            "https://docs.synthesia.io/docs/synthesia-avatars.md".into(),
            "https://docs.synthesia.io/docs/avatar.md".into(),
            "https://docs.synthesia.io/docs/studio-avatars.md".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in
            extract_markdown_models(res.body, "synthesia", res.url, &["express-", "synthesia-"])
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_synthesia_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

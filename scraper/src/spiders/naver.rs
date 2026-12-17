use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const NAVER_PREFIXES: &[&str] = &["hyperclova", "hcx-", "clir-"];

pub struct NaverSpider;

impl Spider for NaverSpider {
    fn name(&self) -> &str {
        "naver"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://api.ncloud-docs.com/docs/en/clovastudio-chatcompletionsv3.md".into(),
            "https://api.ncloud-docs.com/docs/en/clovastudio-openaicompatibility.md".into(),
            "https://api.ncloud-docs.com/docs/en/clovastudio-chatcompletionsv3-thinking.md".into(),
            "https://huggingface.co/api/models?author=naver-hyperclovax&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "naver", &["naver-hyperclovax/"], &["hyperclova"])?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let candidates = if res.url.ends_with(".md") {
            extract_markdown_models(res.body, "naver", res.url, NAVER_PREFIXES)
                .into_iter()
                .chain(extract_model_ids(res.body, "naver", res.url))
                .collect::<Vec<_>>()
        } else {
            extract_model_ids(res.body, "naver", res.url)
        };
        for m in candidates {
            let lower = m.id.to_ascii_lowercase();
            if NAVER_PREFIXES.iter().any(|p| lower.starts_with(p))
                && !lower.ends_with("-latest")
                && seen.insert(lower)
            {
                models.push(m);
            }
        }
        Ok(SpiderOutput::new().items(models))
    }
}

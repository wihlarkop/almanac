use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const LLMS_FULL_URL: &str = "https://www.nomic.ai/llms-full.txt";
const HF_API_URL: &str =
    "https://huggingface.co/api/models?author=nomic-ai&sort=lastModified&direction=-1&limit=100";

const NOMIC_HF_PREFIXES: &[&str] = &[
    "nomic-embed-",
    "colnomic-embed-",
    "coderank",
    "modernbert-embed-base",
    "nomic-bert-",
    "nomic-xlm-",
];

pub struct NomicSpider;

impl Spider for NomicSpider {
    fn name(&self) -> &str {
        "nomic"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_FULL_URL.into(), HF_API_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == HF_API_URL {
            return Ok(SpiderOutput::new().items(extract_hf_models(
                res.body,
                "nomic",
                &["nomic-ai/"],
                NOMIC_HF_PREFIXES,
            )?));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "nomic", res.url, &["nomic-embed-"])
            .into_iter()
            .chain(extract_model_ids(res.body, "nomic", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if m.id.starts_with("nomic-embed-")
                && !m.id.ends_with("-latest")
                && seen.insert(m.id.clone())
            {
                models.push(m);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

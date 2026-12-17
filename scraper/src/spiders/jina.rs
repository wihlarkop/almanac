use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct JinaSpider;

impl Spider for JinaSpider {
    fn name(&self) -> &str {
        "jina"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://jina.ai/models/".into(),
            "https://jina.ai/embeddings/".into(),
            "https://jina.ai/reranker/".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "jina", res.url);
        models.retain(|m| {
            (m.id.starts_with("jina-") || m.id.starts_with("reader-lm-"))
                && !m.id.ends_with("-latest")
                && !matches!(
                    m.id.as_str(),
                    "jina-ai"
                        | "jina-api"
                        | "jina-docs"
                        | "jina-sdk"
                        | "jina-cli"
                        | "jina-cloud"
                        | "jina-embeddings"
                        | "jina-reranker"
                )
        });
        Ok(SpiderOutput::new().items(models))
    }
}

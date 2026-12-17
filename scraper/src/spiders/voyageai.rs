use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct VoyageAiSpider;

impl Spider for VoyageAiSpider {
    fn name(&self) -> &str {
        "voyageai"
    }

    fn start_urls(&self) -> Vec<String> {
        // Voyage splits its catalog across separate docs pages — embeddings,
        // rerankers, multimodal and pricing each live on their own page.
        vec![
            "https://docs.voyageai.com/docs/embeddings".into(),
            "https://docs.voyageai.com/docs/reranker".into(),
            "https://docs.voyageai.com/docs/multimodal-embeddings".into(),
            "https://docs.voyageai.com/docs/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "voyageai", res.url);
        // Voyage AI model IDs: voyage-*, rerank-* (must include a version digit and exclude docs/API slugs).
        models.retain(|m| {
            let id = m.id.as_str();
            let prefix_ok = id.starts_with("voyage-") || id.starts_with("rerank-");
            let has_digit = id.bytes().any(|b| b.is_ascii_digit());
            let noise_suffix = [
                "-latest",
                "-api",
                "-docs",
                "-sdk",
                "-key",
                "-guide",
                "-pricing",
                "-client",
                "-example",
                "-request",
                "-response",
            ]
            .iter()
            .any(|s| id.ends_with(s));
            prefix_ok && has_digit && !noise_suffix
        });
        Ok(SpiderOutput::new().items(models))
    }
}

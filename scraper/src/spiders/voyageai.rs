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
        // Voyage AI model IDs: voyage-*, rerank-*
        models.retain(|m| {
            (m.id.starts_with("voyage-") || m.id.starts_with("rerank-"))
                && !m.id.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

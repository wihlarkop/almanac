use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct ByteDanceSpider;

impl Spider for ByteDanceSpider {
    fn name(&self) -> &str {
        "bytedance"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://www.volcengine.com/docs/82379/1382513".into(),
            "https://docs.byteplus.com/en/docs/ModelArk/1544106".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "bytedance", res.url);
        // Keep only known ByteDance model families — the Volcengine/BytePlus docs pages
        // embed JS bundles (e.g. react-dom) that pass the generic heuristic.
        models.retain(|m| {
            m.id.starts_with("doubao-")
                || m.id.starts_with("seed-")
                || m.id.starts_with("seed3d-")
                || m.id.starts_with("seedance-")
                || m.id.starts_with("seedream-")
                || m.id.starts_with("dola-")
                || m.id.starts_with("dreamina-")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

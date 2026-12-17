use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct AlibabaSpider;

impl Spider for AlibabaSpider {
    fn name(&self) -> &str {
        "alibaba"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://www.alibabacloud.com/help/en/model-studio/getting-started/models".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "alibaba", res.url);
        // Keep only first-party Alibaba/Tongyi model IDs (qwen*, wan*, z-image-*),
        // excluding third-party models hosted on Model Studio.
        models.retain(|m| {
            let lower = m.id.to_lowercase();
            lower.starts_with("qwen") || lower.starts_with("wan") || lower.starts_with("z-image-")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

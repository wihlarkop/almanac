use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct BaiduSpider;

impl Spider for BaiduSpider {
    fn name(&self) -> &str {
        "baidu"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://intl.cloud.baidu.com/en/doc/qianfan/s/7m95lyy43-intl-en".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "baidu", res.url);
        // Retain only first-party Baidu ERNIE models, excluding third-party models on Qianfan.
        models.retain(|m| m.id.to_lowercase().starts_with("ernie-"));
        Ok(SpiderOutput::new().items(models))
    }
}

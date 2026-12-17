use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

pub struct BaiduSpider;

impl Spider for BaiduSpider {
    fn name(&self) -> &str {
        "baidu"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://intl.cloud.baidu.com/en/doc/qianfan/s/7m95lyy43-intl-en".into(),
            "https://huggingface.co/api/models?author=baidu&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "baidu", &["baidu/"], &["ernie-"])?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "baidu", res.url);
        // Retain only first-party Baidu ERNIE models, excluding third-party models on Qianfan.
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            lower.starts_with("ernie-") && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

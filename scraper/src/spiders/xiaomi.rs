use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

pub struct XiaomiSpider;

impl Spider for XiaomiSpider {
    fn name(&self) -> &str {
        "xiaomi"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://mimo.mi.com/platform/docs".into(),
            "https://huggingface.co/api/models?author=XiaomiMiMo&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "xiaomi", &["XiaomiMiMo/"], &["mimo-"])?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "xiaomi", res.url);
        // Xiaomi MiMo model IDs: mimo-*
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            lower.starts_with("mimo-") && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

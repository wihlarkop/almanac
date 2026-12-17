use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const PRICING_URL: &str = "https://api-docs.deepseek.com/quick_start/pricing";
const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=deepseek-ai&sort=lastModified&direction=-1&limit=100";

pub struct DeepSeekSpider;

impl Spider for DeepSeekSpider {
    fn name(&self) -> &str {
        "deepseek"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![PRICING_URL.into(), HF_MODELS_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut items = if res.url.starts_with("https://huggingface.co/api/models") {
            extract_hf_models(res.body, "deepseek", &["deepseek-ai/"], &["deepseek-"])?
        } else {
            extract_model_ids(res.body, "deepseek", res.url)
        };
        items.retain(|m| is_deepseek_model_id(&m.id));
        Ok(SpiderOutput::new().items(items))
    }
}

fn is_deepseek_model_id(id: &str) -> bool {
    id.starts_with("deepseek-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

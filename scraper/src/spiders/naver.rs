use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;

const NAVER_PREFIXES: &[&str] = &["hyperclova", "hcx-", "clir-"];

pub struct NaverSpider;

impl Spider for NaverSpider {
    fn name(&self) -> &str {
        "naver"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://api.ncloud-docs.com/docs/en/ai-naver-clovastudio-summary".into(),
            "https://huggingface.co/api/models?author=naver-clova-ix&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models =
                extract_hf_models(res.body, "naver", &["naver-clova-ix/"], NAVER_PREFIXES)?;
            models.retain(|m| !m.id.ends_with("-latest"));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut models = extract_model_ids(res.body, "naver", res.url);
        models.retain(|m| {
            let lower = m.id.to_ascii_lowercase();
            NAVER_PREFIXES.iter().any(|p| lower.starts_with(p)) && !lower.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

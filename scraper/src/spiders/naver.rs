use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;

pub struct NaverSpider;

impl Spider for NaverSpider {
    fn name(&self) -> &str {
        "naver"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://api.ncloud-docs.com/docs/en/ai-naver-clovastudio-summary".into(),
            "https://clovastudio.stream.naver.com/".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "naver", res.url);
        models.retain(|m| {
            (m.id.starts_with("hcx-")
                || m.id.starts_with("hyperclova-")
                || m.id.starts_with("clir-"))
                && !m.id.ends_with("-latest")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

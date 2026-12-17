use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct InternLmSpider;

impl Spider for InternLmSpider {
    fn name(&self) -> &str {
        "internlm"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=internlm&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=internlm&sort=downloads&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=OpenGVLab&sort=lastModified&direction=-1&limit=100".into(),
            "https://huggingface.co/api/models?author=OpenGVLab&sort=downloads&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "internlm",
            &["internlm/", "OpenGVLab/"],
            &["internlm", "internvl", "intern-s1", "intern-s2"],
        )?;
        models.retain(|m| !m.id.ends_with("-pretrained") && !m.id.ends_with("-sft"));
        Ok(SpiderOutput::new().items(models))
    }
}

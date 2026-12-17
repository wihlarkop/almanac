use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct AllenAiSpider;

impl Spider for AllenAiSpider {
    fn name(&self) -> &str {
        "allenai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=allenai&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://huggingface.co/api/models?author=allenai&sort=downloads&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "allenai",
            &["allenai/"],
            &["olmo-", "olmoe-", "molmo", "olmocr-", "olmicro-", "bolmo-"],
        )?;
        models.retain(|m| {
            !m.id.ends_with("-stage1")
                && !m.id.ends_with("-stage2")
                && !m.id.ends_with("-early-training")
                && !m.id.ends_with("-sft")
                && !m.id.ends_with("-dpo")
                && !m.id.ends_with("-rlvr1")
                && !m.id.ends_with("-rlvr2")
                && !m.id.ends_with("-tb")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

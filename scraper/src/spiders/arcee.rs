use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct ArceeSpider;

impl Spider for ArceeSpider {
    fn name(&self) -> &str {
        "arcee"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=arcee-ai&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://huggingface.co/api/models?author=arcee-ai&sort=downloads&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "arcee",
            &["arcee-ai/"],
            &[
                "afm-",
                "trinity-",
                "virtuoso-",
                "caller",
                "maestro",
                "arcee-",
                "supernova-",
                "llama-3.1-supernova-",
                "homunculus",
            ],
        )?;
        models.retain(|m| {
            !m.id.ends_with("-mlx-5bit")
                && !m.id.ends_with("-pre-anneal")
                && !m.id.ends_with("-predistill")
                && !m.id.ends_with("-kda-nope")
                && !m.id.ends_with("-kda-only")
                && !m.id.ends_with("-ov")
                && !m.id.ends_with("-beta")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

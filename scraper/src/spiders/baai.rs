use anyhow::Result;

use crate::spider::{HtmlResponse, Spider, SpiderOutput};

pub struct BaaiSpider;

impl Spider for BaaiSpider {
    fn name(&self) -> &str {
        "baai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=BAAI&sort=lastModified&direction=-1&limit=100"
                .into(),
            "https://huggingface.co/api/models?author=BAAI&sort=downloads&direction=-1&limit=100"
                .into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = crate::spiders::hf::extract_hf_models(
            res.body,
            "baai",
            &["BAAI/"],
            &["bge-", "emu", "aquila", "omnigen", "robobrain2"],
        )?;
        models.retain(|m| {
            !m.id.ends_with("-intermediate")
                && !m.id.ends_with("-stage1")
                && !m.id.ends_with("-visiontokenizer")
                && !m.id.ends_with("-s1")
                && !m.id.ends_with("-s2")
        });
        Ok(SpiderOutput::new().items(models))
    }
}

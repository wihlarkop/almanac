use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://docs.ltx.io/llms.txt";
const HF_API_URL: &str =
    "https://huggingface.co/api/models?author=Lightricks&sort=lastModified&direction=-1&limit=100";

pub struct LightricksSpider;

fn is_allowed_ltx_id(id: &str) -> bool {
    (id.starts_with("ltx-") || id.starts_with("ltxv"))
        && !id.ends_with("-latest")
        && !matches!(id, "ltx-api" | "ltx-docs" | "ltx-sdk" | "ltx-studio")
}

impl Spider for LightricksSpider {
    fn name(&self) -> &str {
        "lightricks"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            LLMS_TXT_URL.into(),
            "https://docs.ltx.io/models/ltx-2-5.md".into(),
            "https://docs.ltx.io/models/ltx-2-3.md".into(),
            HF_API_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == HF_API_URL {
            return Ok(SpiderOutput::new().items(extract_hf_models(
                res.body,
                "lightricks",
                &["Lightricks/"],
                &["ltx-", "ltxv"],
            )?));
        }

        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["/models/", "/pricing.md", "/migrate-v1-to-v2.md"],
                30,
            )
            .into_iter()
            .filter(|u| u.ends_with(".md"))
            .take(10)
            .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_markdown_models(res.body, "lightricks", res.url, &["ltx-", "ltxv"])
            .into_iter()
            .chain(extract_model_ids(res.body, "lightricks", res.url))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_ltx_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

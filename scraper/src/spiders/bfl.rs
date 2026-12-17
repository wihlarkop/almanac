use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://docs.bfl.ml/llms.txt";
const HF_API_URL: &str = "https://huggingface.co/api/models?author=black-forest-labs&sort=lastModified&direction=-1&limit=100";

const TARGET_FOLLOW_PATHS: &[&str] = &[
    "/quick_start/pricing.md",
    "/flux_3_1/flux31_image_overview.md",
    "/flux_3_1/flux31_video_overview.md",
    "/flux_3/flux3_overview.md",
    "/flux_3/flux3_image_generate.md",
    "/flux_3/flux3_image_klein.md",
    "/flux_3/flux3_video.md",
    "/flux_2/flux2_overview.md",
    "/kontext/kontext_overview.md",
    "/flux_models/flux_1_1_pro.md",
    "/flux_models/flux_1_1_pro_ultra_raw.md",
    "/flux_1_fill.md",
];

pub struct BflSpider;

fn is_allowed_bfl_id(id: &str) -> bool {
    (id.starts_with("flux-") || id.starts_with("flux."))
        && !id.ends_with("-latest")
        && !id.ends_with("-comfy")
        && !id.ends_with("-pup")
        && !id.ends_with("-lora")
        && !matches!(id, "flux-api" | "flux-docs" | "flux-overview" | "flux-sdk")
}

impl Spider for BflSpider {
    fn name(&self) -> &str {
        "bfl"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![LLMS_TXT_URL.into(), HF_API_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == HF_API_URL {
            return Ok(SpiderOutput::new().items(extract_hf_models(
                res.body,
                "bfl",
                &["black-forest-labs/"],
                &["flux"],
            )?));
        }

        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(res.body, res.url, TARGET_FOLLOW_PATHS, 16)
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for mut m in extract_model_ids(res.body, "bfl", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "bfl",
                res.url,
                &["flux-", "flux."],
            ))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_bfl_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

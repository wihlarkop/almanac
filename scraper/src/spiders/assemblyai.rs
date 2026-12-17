use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use std::collections::HashSet;

const LLMS_TXT_URL: &str = "https://www.assemblyai.com/docs/llms.txt";
const DOCS_URL: &str = "https://www.assemblyai.com/docs";
const MODELS_MD_URL: &str = "https://www.assemblyai.com/docs/getting-started/models.md";
const DEPRECATIONS_MD_URL: &str =
    "https://www.assemblyai.com/docs/getting-started/model-versions-and-deprecations.md";

pub struct AssemblyAiSpider;

fn is_allowed_assemblyai_id(id: &str) -> bool {
    let prefix_ok =
        id.starts_with("assemblyai-") || id.starts_with("universal-") || id.starts_with("slam-");
    if !prefix_ok || id.ends_with("-latest") {
        return false;
    }
    if id.contains("-on-")
        || id.contains("-docs-")
        || id.contains("-sagemaker")
        || id.contains("-documentation")
        || id.contains("-integration-")
        || id.contains("-migration")
        || id.ends_with("-mdx")
        || id.ends_with("-streaming")
        || id.ends_with("-api")
        || id.ends_with("-guide")
    {
        return false;
    }
    !matches!(
        id,
        "assemblyai-api"
            | "assemblyai-docs"
            | "assemblyai-sdk"
            | "assemblyai-esp32"
            | "assemblyai-fff14a6f"
            | "assemblyai-related"
            | "universal-api"
    )
}

impl Spider for AssemblyAiSpider {
    fn name(&self) -> &str {
        "assemblyai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            DEPRECATIONS_MD_URL.into(),
            LLMS_TXT_URL.into(),
            DOCS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let follow_urls = if res.url == LLMS_TXT_URL {
            extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["llms-full", "speech", "universal", "slam", "model"],
                40,
            )
            .into_iter()
            .filter(|u| {
                !u.contains("llm-gateway")
                    && (u.contains("llms-full") || u.ends_with(".md") || u.ends_with(".txt"))
            })
            .take(10)
            .collect()
        } else {
            Vec::new()
        };

        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "assemblyai", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "assemblyai",
                res.url,
                &["assemblyai-", "universal-", "slam-"],
            ))
        {
            m.id = m.id.trim_end_matches('.').to_string();
            if is_allowed_assemblyai_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Surface canonical bare IDs `best` and `nano` only when explicitly quoted/backticked as model IDs.
        for canonical in ["best", "nano"] {
            let backticked = format!("`{canonical}`");
            let json_single = format!("\"speech_model\": \"{canonical}\"");
            let json_list = format!("\"{canonical}\"");
            let has_canonical = res.body.contains(&backticked)
                || res.body.contains(&json_single)
                || ((res.body.contains("speech_models") || res.body.contains("speech_model"))
                    && res.body.contains(&json_list));
            if has_canonical && seen.insert(canonical.to_string()) {
                models.push(ScrapedModel {
                    id: canonical.to_string(),
                    provider: "assemblyai".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput {
            items: models,
            follow_urls,
        })
    }
}

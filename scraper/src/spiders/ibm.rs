use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};

pub struct IbmSpider;

impl Spider for IbmSpider {
    fn name(&self) -> &str {
        "ibm"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/api/models?author=ibm-granite&sort=lastModified&direction=-1&limit=100".into(),
            "https://www.ibm.com/granite/docs/models/granite4-1".into(),
            "https://www.ibm.com/granite/docs/models/granite4-2".into(),
            "https://www.ibm.com/granite/docs/models/granite4-0".into(),
            "https://www.ibm.com/granite/docs/models/docling".into(),
            "https://www.ibm.com/granite/docs/models/embedding".into(),
            "https://www.ibm.com/granite/docs/models/guardian".into(),
            "https://www.ibm.com/granite/docs/models/speech".into(),
            "https://www.ibm.com/granite/docs/models/vision".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(
                res.body,
                "ibm",
                &["ibm-granite/"],
                &["granite-", "docling-"],
            )?;
            models.retain(|m| is_ibm_first_party_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for m in extract_model_ids(res.body, "ibm", res.url) {
            let lower = m.id.to_ascii_lowercase();
            if is_ibm_first_party_id(&lower) && seen.insert(lower.clone()) {
                models.push(ScrapedModel { id: lower, ..m });
            }
        }

        // Granite Docusaurus pages reference `ibm-granite/<slug>` in code blocks and HF links,
        // which `extract_model_ids` skips because of `/`. Extract those while skipping HF
        // `/collections/` URLs and 24-hex-char collection IDs.
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, a[href]") {
            for el in doc.select(&sel) {
                let text = el.text().collect::<String>();
                collect_ibm_granite_refs(&text, res.url, &mut seen, &mut models);
                if let Some(href) = el.value().attr("href")
                    && !href.contains("/collections/")
                {
                    collect_ibm_granite_refs(href, res.url, &mut seen, &mut models);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_ibm_first_party_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if !(lower.starts_with("granite-") || lower.starts_with("docling-")) {
        return false;
    }
    if lower.ends_with("-latest")
        || lower.ends_with("-webgpu")
        || lower.ends_with("-demo")
        || lower.ends_with("-language-models")
        || lower.ends_with("-fp8")
        || lower.ends_with("-mxfp4")
        || lower.ends_with("-nvfp4")
        || lower.ends_with("-mlx")
        || lower.ends_with("-gguf")
    {
        return false;
    }
    // Reject Hugging Face collection URL slugs ending in a 24-hex-char ObjectId.
    if let Some((_, tail)) = lower.rsplit_once('-')
        && tail.len() == 24
        && tail.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return false;
    }
    true
}

fn collect_ibm_granite_refs(
    input: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
    models: &mut Vec<ScrapedModel>,
) {
    let lower_input = input.to_ascii_lowercase();
    let mut rest = lower_input.as_str();
    while let Some(idx) = rest.find("ibm-granite/") {
        let after = &rest[idx + "ibm-granite/".len()..];
        let end = after
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '_' | '-'))
            .unwrap_or(after.len());
        let slug = after[..end].trim_end_matches('.');
        if looks_like_model_id(slug) && is_ibm_first_party_id(slug) && seen.insert(slug.to_string())
        {
            models.push(ScrapedModel {
                id: slug.to_string(),
                provider: "ibm".into(),
                source_url: source_url.into(),
                ..Default::default()
            });
        }
        rest = &after[end..];
    }
}

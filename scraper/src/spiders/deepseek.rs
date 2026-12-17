use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const PRICING_URL: &str = "https://api-docs.deepseek.com/quick_start/pricing/";
const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=deepseek-ai&sort=lastModified&direction=-1&limit=100";

pub struct DeepSeekSpider;

impl Spider for DeepSeekSpider {
    fn name(&self) -> &str {
        "deepseek"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![PRICING_URL.into(), HF_MODELS_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut items =
                extract_hf_models(res.body, "deepseek", &["deepseek-ai/"], &["deepseek-"])?;
            items.retain(|m| is_deepseek_model_id(&m.id));
            return Ok(SpiderOutput::new().items(items));
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for m in extract_model_ids(res.body, "deepseek", res.url) {
            if is_deepseek_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }
        // Also inspect HTML table cells (`<td>`, `<th>`) so models like `deepseek-v4-pro`
        // or `DeepSeek-V4-Pro-0813` that aren't wrapped in `<code>` are discovered.
        let doc = Html::parse_document(res.body);
        let cell_sel = Selector::parse("td, th").unwrap();
        for cell in doc.select(&cell_sel) {
            let text = cell.text().collect::<String>();
            for raw in text.split_whitespace() {
                let candidate = raw
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.'))
                    .to_ascii_lowercase();
                if looks_like_model_id(&candidate)
                    && is_deepseek_model_id(&candidate)
                    && seen.insert(candidate.clone())
                {
                    items.push(ScrapedModel {
                        id: candidate,
                        provider: "deepseek".into(),
                        source_url: res.url.into(),
                        ..Default::default()
                    });
                }
            }
        }

        Ok(SpiderOutput::new().items(items))
    }
}

fn is_deepseek_model_id(id: &str) -> bool {
    id.starts_with("deepseek-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

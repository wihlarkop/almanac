use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

pub struct BaiduSpider;

impl Spider for BaiduSpider {
    fn name(&self) -> &str {
        "baidu"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://intl.cloud.baidu.com/en/doc/qianfan/s/7m95lyy43-intl-en".into(),
            "https://intl.cloud.baidu.com/en/doc/qianfan/s/3m7of64lb-intl-en".into(),
            "https://huggingface.co/api/models?author=baidu&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "baidu", &["baidu/"], &["ernie-"])?;
            models.retain(|m| is_allowed_baidu_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();
        for m in extract_model_ids(res.body, "baidu", res.url) {
            let lower = m.id.to_ascii_lowercase();
            if is_allowed_baidu_id(&lower) && seen.insert(lower) {
                models.push(m);
            }
        }

        // Qianfan international docs place canonical model IDs in plain <td> cells rather than <code>.
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, td, th, li") {
            for el in doc.select(&sel) {
                let text: String = el.text().collect();
                for raw in text.split(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '(' | ')' | ',' | ';')
                }) {
                    let token = raw
                        .trim_matches(|c: char| !c.is_alphanumeric())
                        .to_ascii_lowercase();
                    if is_allowed_baidu_id(&token) && seen.insert(token.clone()) {
                        models.push(ScrapedModel {
                            id: token,
                            provider: "baidu".into(),
                            source_url: res.url.into(),
                            ..Default::default()
                        });
                    }
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_allowed_baidu_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.starts_with("ernie-")
        && looks_like_model_id(&lower)
        && !lower.ends_with("-latest")
        && !lower.ends_with("-base")
        && !lower.starts_with("ernie-series")
}

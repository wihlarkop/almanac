use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

pub struct IFlyTekSpider;

impl Spider for IFlyTekSpider {
    fn name(&self) -> &str {
        "iflytek"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://www.xfyun.cn/doc/spark/Web.html".into(),
            "https://huggingface.co/api/models?author=XHToken&sort=lastModified&direction=-1&limit=100".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "iflytek", &["XHToken/"], &["spark-"])?;
            models.retain(|m| is_allowed_iflytek_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for m in extract_model_ids(res.body, "iflytek", res.url) {
            if is_allowed_iflytek_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, td, th, li, p") {
            for el in doc.select(&sel) {
                let text: String = el.text().collect();
                for raw in text.split(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '"' | '\''
                                | '`'
                                | '('
                                | ')'
                                | '['
                                | ']'
                                | '<'
                                | '>'
                                | ','
                                | ';'
                                | ':'
                                | '：'
                                | '/'
                        )
                }) {
                    let token = raw.trim_end_matches('.').to_ascii_lowercase();
                    if is_allowed_iflytek_id(&token) && seen.insert(token.clone()) {
                        models.push(ScrapedModel {
                            id: token,
                            provider: "iflytek".into(),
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

fn is_allowed_iflytek_id(id: &str) -> bool {
    if matches!(
        id,
        "4.0ultra" | "generalv3" | "generalv3.5" | "max-32k" | "pro-128k"
    ) {
        return true;
    }
    if !id.starts_with("spark-") || !looks_like_model_id(id) {
        return false;
    }
    // Reject API hostnames (e.g. spark-api.xf-yun.com), SDK repo slugs, and -base HF weights.
    if id.starts_with("spark-api")
        || id.starts_with("spark-openapi")
        || id.ends_with("-base")
        || id.ends_with("-python")
        || id.ends_with(".com")
        || id.ends_with(".cn")
        || id.ends_with(".net")
        || id.ends_with(".org")
    {
        return false;
    }
    true
}

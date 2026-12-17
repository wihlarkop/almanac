use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use scraper::{Html, Selector};

pub struct RespanSpider;

impl Spider for RespanSpider {
    fn name(&self) -> &str {
        "respan"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://huggingface.co/respanai".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut model in extract_model_ids(res.body, "respan", res.url) {
            model.id = model.id.to_ascii_lowercase();
            if is_respan_span_id(&model.id) && seen.insert(model.id.clone()) {
                models.push(model);
            }
        }

        let doc = Html::parse_document(res.body);
        let link_sel = Selector::parse("a[href]").unwrap();
        for el in doc.select(&link_sel) {
            if let Some(href) = el.value().attr("href") {
                let lower_href = href.to_ascii_lowercase();
                if let Some(idx) = lower_href.find("respanai/") {
                    let after = &lower_href[idx + "respanai/".len()..];
                    let slug = after
                        .split(['/', '?', '#'])
                        .next()
                        .unwrap_or("")
                        .trim_matches(|c: char| !c.is_ascii_alphanumeric());
                    if is_respan_span_id(slug) && seen.insert(slug.to_string()) {
                        models.push(ScrapedModel {
                            id: slug.to_string(),
                            provider: "respan".into(),
                            display_name: None,
                            context_window: None,
                            max_output_tokens: None,
                            input_price: None,
                            input_price_candidates: Vec::new(),
                            output_price: None,
                            price_currency: None,
                            price_unit: None,
                            source_url: res.url.into(),
                        });
                    }
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_respan_span_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    id.starts_with("span-")
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

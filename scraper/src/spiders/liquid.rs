use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use scraper::{Html, Selector};

pub struct LiquidSpider;

impl Spider for LiquidSpider {
    fn name(&self) -> &str {
        "liquid"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://huggingface.co/LiquidAI".into(),
            "https://www.liquid.ai".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut model in extract_model_ids(res.body, "liquid", res.url) {
            model.id = model.id.to_ascii_lowercase();
            if is_first_party_liquid_id(&model.id) && seen.insert(model.id.clone()) {
                models.push(model);
            }
        }

        // Also scan code/pre elements and Hugging Face `/LiquidAI/<repo>` links so
        // short decision IDs (e.g. `d1.2`) and mixed-case HF slugs are captured.
        let doc = Html::parse_document(res.body);
        let code_sel = Selector::parse("code, pre").unwrap();
        for el in doc.select(&code_sel) {
            let text = el.text().collect::<String>();
            for token in text.split_whitespace() {
                let cleaned = token
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                    .to_ascii_lowercase();
                if is_first_party_liquid_id(&cleaned) && seen.insert(cleaned.clone()) {
                    push_liquid_model(&mut models, cleaned, res.url);
                }
            }
        }

        let link_sel = Selector::parse("a[href]").unwrap();
        for el in doc.select(&link_sel) {
            if let Some(href) = el.value().attr("href")
                && let Some(idx) = href.find("LiquidAI/")
            {
                let after = &href[idx + "LiquidAI/".len()..];
                let slug = after
                    .split(['/', '?', '#'])
                    .next()
                    .unwrap_or("")
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                    .to_ascii_lowercase();
                if is_first_party_liquid_id(&slug) && seen.insert(slug.clone()) {
                    push_liquid_model(&mut models, slug, res.url);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_valid_catalog_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn is_first_party_liquid_id(id: &str) -> bool {
    is_valid_catalog_id(id)
        && (id.starts_with("d1.") || id.starts_with("d1-") || id.starts_with("lfm"))
}

fn push_liquid_model(models: &mut Vec<ScrapedModel>, id: String, source_url: &str) {
    models.push(ScrapedModel {
        id,
        provider: "liquid".into(),
        display_name: None,
        context_window: None,
        max_output_tokens: None,
        input_price: None,
        input_price_candidates: Vec::new(),
        output_price: None,
        price_currency: None,
        price_unit: None,
        source_url: source_url.into(),
    });
}

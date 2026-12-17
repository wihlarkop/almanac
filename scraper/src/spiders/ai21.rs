use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use crate::spiders::hf::extract_hf_models;
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const JAMBA_MODELS_URL: &str = "https://docs.ai21.com/docs/jamba-foundation-models.md";
const PRICING_URL: &str = "https://www.ai21.com/pricing/";
const LLMS_TXT_URL: &str = "https://docs.ai21.com/llms.txt";
const HF_MODELS_URL: &str =
    "https://huggingface.co/api/models?author=ai21labs&sort=lastModified&direction=-1&limit=100";

pub struct Ai21Spider;

impl Spider for Ai21Spider {
    fn name(&self) -> &str {
        "ai21"
    }

    fn start_urls(&self) -> Vec<String> {
        // Note: `docs/overview.md` is a prose landing page with no model IDs;
        // `jamba-foundation-models.md` and `llms.txt` cover the official API docs.
        vec![
            JAMBA_MODELS_URL.into(),
            PRICING_URL.into(),
            LLMS_TXT_URL.into(),
            HF_MODELS_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url.starts_with("https://huggingface.co/api/models") {
            let mut models = extract_hf_models(res.body, "ai21", &["ai21labs/"], &["jamba-"])?;
            models.retain(|m| is_ai21_model_id(&m.id));
            return Ok(SpiderOutput::new().items(models));
        }

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        if res.url.trim_end_matches('/') == PRICING_URL.trim_end_matches('/') {
            for m in extract_pricing_cards(res.body, res.url) {
                if is_ai21_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        }
        if !is_html_document(res.body) {
            for m in extract_markdown_models(res.body, "ai21", res.url, &["jamba-"]) {
                if is_ai21_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
        }
        for m in extract_model_ids(res.body, "ai21", res.url) {
            if is_ai21_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }

        let mut follow_urls = Vec::new();
        if res.url.trim_end_matches('/') == LLMS_TXT_URL {
            for url in extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["/docs/jamba", "/docs/models", "jamba"],
                10,
            ) {
                let t = url.trim_end_matches('/');
                if t != LLMS_TXT_URL && t != JAMBA_MODELS_URL && !follow_urls.contains(&url) {
                    follow_urls.push(url);
                }
            }
        }

        Ok(SpiderOutput { items, follow_urls })
    }
}

fn extract_pricing_cards(html: &str, source_url: &str) -> Vec<ScrapedModel> {
    let doc = Html::parse_document(html);
    let card_sel = Selector::parse(".card").unwrap();
    let title_sel = Selector::parse("h3.card__title, .card__title").unwrap();
    let footer_sel = Selector::parse(".card__footer").unwrap();

    let mut out = Vec::new();
    for card in doc.select(&card_sel) {
        let Some(title_el) = card.select(&title_sel).next() else {
            continue;
        };
        let title = title_el.text().collect::<String>();
        let title_norm = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let model_id = match title_norm.to_ascii_lowercase().as_str() {
            "jamba mini" => "jamba-mini",
            "jamba large" => "jamba-large",
            _ => continue,
        };
        let Some(footer_el) = card.select(&footer_sel).next() else {
            continue;
        };
        let footer = footer_el.text().collect::<String>();
        let (input_price, output_price) = parse_ai21_card_prices(&footer);
        if input_price.is_none() && output_price.is_none() {
            continue;
        }
        out.push(ScrapedModel {
            id: model_id.into(),
            provider: "ai21".into(),
            display_name: Some(title_norm),
            input_price,
            output_price,
            price_currency: Some("USD".into()),
            price_unit: Some("per_1m_tokens".into()),
            source_url: source_url.into(),
            ..Default::default()
        });
    }
    out
}

fn parse_ai21_card_prices(text: &str) -> (Option<f64>, Option<f64>) {
    let mut input = None;
    let mut output = None;
    for chunk in text.split("tokens") {
        let lower = chunk.to_ascii_lowercase();
        let Some(dollar_pos) = chunk.find('$') else {
            continue;
        };
        if !lower.contains("1m") {
            continue;
        }
        let price = chunk[dollar_pos + 1..]
            .trim_start()
            .split(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .and_then(|s| s.parse::<f64>().ok());
        if let Some(p) = price {
            if lower.contains("input") {
                input = Some(p);
            } else if lower.contains("output") {
                output = Some(p);
            }
        }
    }
    (input, output)
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_ai21_model_id(id: &str) -> bool {
    id.starts_with("jamba-")
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://docs.inceptionlabs.ai/get-started/models.md";
const DECISIONS_MD_URL: &str = "https://docs.inceptionlabs.ai/capabilities/decisions.md";
const LLMS_TXT_URL: &str = "https://docs.inceptionlabs.ai/llms.txt";

pub struct InceptionSpider;

impl Spider for InceptionSpider {
    fn name(&self) -> &str {
        "inception"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            MODELS_MD_URL.into(),
            DECISIONS_MD_URL.into(),
            LLMS_TXT_URL.into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let is_html = is_html_document(res.body);

        if !is_html {
            if res.url.trim_end_matches('/') == MODELS_MD_URL {
                for m in extract_models_table(res.body, res.url) {
                    if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                        models.push(m);
                    }
                }
            }
            for m in extract_markdown_models(res.body, "inception", res.url, &["mercury-"]) {
                if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
            if has_bare_mercury_markdown(res.body) && seen.insert("mercury".to_string()) {
                models.push(bare_mercury(res.url));
            }
        } else {
            if has_bare_mercury_html(res.body) && seen.insert("mercury".to_string()) {
                models.push(bare_mercury(res.url));
            }
            for m in extract_model_ids(res.body, "inception", res.url) {
                if is_inception_model_id(&m.id) && seen.insert(m.id.clone()) {
                    models.push(m);
                }
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn extract_models_table(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        // Leading/trailing '|' yields empty first/last slices: expect >= 9 columns inside.
        if cols.len() < 9 {
            continue;
        }
        let name_cell = cols[1].trim_matches('*').trim();
        let id = name_cell.to_ascii_lowercase().replace(' ', "-");
        if !is_inception_model_id(&id) || id == "mercury" {
            continue;
        }

        let input_prices = extract_dollar_amounts(cols[2]);
        let output_prices = extract_dollar_amounts(cols[4]);
        let input_price = input_prices.last().copied().filter(|&p| p > 0.0);
        let input_price_candidates: Vec<f64> =
            input_prices.into_iter().filter(|&p| p > 0.0).collect();
        let output_price = output_prices.last().copied().filter(|&p| p > 0.0);
        let has_price = input_price.is_some() || output_price.is_some();

        let context_window = parse_single_context(cols[6]);
        let max_output_tokens = parse_plain_token_count(cols[7]);

        out.push(ScrapedModel {
            id,
            provider: "inception".into(),
            display_name: Some(name_cell.to_string()),
            context_window,
            max_output_tokens,
            input_price,
            input_price_candidates,
            output_price,
            price_currency: has_price.then(|| "USD".to_string()),
            price_unit: has_price.then(|| "per_1m_tokens".to_string()),
            source_url: source_url.into(),
        });
    }
    out
}

fn extract_dollar_amounts(cell: &str) -> Vec<f64> {
    let mut vals = Vec::new();
    let mut rest = cell;
    while let Some(pos) = rest.find('$') {
        let after = &rest[pos + 1..];
        let num_str: String = after
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(v) = num_str.parse::<f64>() {
            vals.push(v);
        }
        rest = after;
    }
    vals
}

fn parse_single_context(cell: &str) -> Option<u64> {
    let cleaned = cell.trim();
    if let Some(after) = cleaned.strip_prefix("Chat:") {
        return parse_plain_token_count(after.trim());
    }
    None
}

fn parse_plain_token_count(text: &str) -> Option<u64> {
    let cleaned = text.trim().replace(',', "").to_ascii_lowercase();
    if cleaned.is_empty() || cleaned == "—" || cleaned == "-" {
        return None;
    }
    if let Some(num) = cleaned.strip_suffix('m') {
        return num.parse::<f64>().ok().map(|v| (v * 1_000_000.0) as u64);
    }
    if let Some(num) = cleaned.strip_suffix('k') {
        return num.parse::<f64>().ok().map(|v| (v * 1_000.0) as u64);
    }
    cleaned.parse::<u64>().ok()
}

fn bare_mercury(source_url: &str) -> ScrapedModel {
    ScrapedModel {
        id: "mercury".into(),
        provider: "inception".into(),
        source_url: source_url.into(),
        ..Default::default()
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_inception_model_id(id: &str) -> bool {
    (id == "mercury" || id.starts_with("mercury-"))
        && !id.ends_with("-latest")
        && !id.ends_with('.')
        && !id.ends_with('-')
        && !id.ends_with('_')
}

fn has_bare_mercury_markdown(body: &str) -> bool {
    body.contains("`mercury`")
}

fn has_bare_mercury_html(html: &str) -> bool {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("code, pre").unwrap();
    doc.select(&sel).any(|el| {
        el.text()
            .collect::<String>()
            .split_whitespace()
            .any(|tok| tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == "mercury")
    })
}

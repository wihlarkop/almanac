use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};

const API_MODELS_URL: &str = "https://api.jina.ai/v1/models";
const MODELS_LLMS_URL: &str = "https://jina.ai/models/llms.txt";

pub struct JinaSpider;

impl Spider for JinaSpider {
    fn name(&self) -> &str {
        "jina"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![API_MODELS_URL.into(), MODELS_LLMS_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        if res.url == API_MODELS_URL {
            return Ok(SpiderOutput::new().items(extract_jina_api_models(res.body, res.url)?));
        }

        Ok(SpiderOutput::new().items(extract_jina_llms_models(res.body, res.url)))
    }
}

fn extract_jina_api_models(body: &str, source_url: &str) -> Result<Vec<ScrapedModel>> {
    let parsed: serde_json::Value = serde_json::from_str(body)?;
    let Some(entries) = parsed["data"].as_array() else {
        return Ok(Vec::new());
    };

    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for entry in entries {
        let Some(raw_id) = entry["id"].as_str() else {
            continue;
        };
        let Some(slug) = raw_id.strip_prefix("jina-ai/") else {
            continue;
        };
        let id = slug.trim().to_ascii_lowercase();
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }

        let display_name = entry["name"]
            .as_str()
            .map(|n| n.strip_prefix("Jina AI: ").unwrap_or(n).trim().to_string())
            .filter(|n| !n.is_empty());
        let context_window = entry["context_length"].as_u64().filter(|&v| v > 0);
        let max_output_tokens = entry["max_output_length"].as_u64().filter(|&v| v > 0);

        let pricing_obj = entry["pricing"].as_object();
        let currency_ok = pricing_obj
            .and_then(|p| p.get("currency"))
            .and_then(|v| v.as_str())
            .is_none_or(|c| c.eq_ignore_ascii_case("USD"));
        let has_extra_surcharge = pricing_obj.is_some_and(|p| {
            ["image", "request", "input_cache_read", "input_cache_write"]
                .iter()
                .any(|key| p.get(*key).is_some_and(has_nonzero_or_unparsed_charge))
        });

        let (input_price, output_price, price_currency, price_unit) = if currency_ok
            && !has_extra_surcharge
        {
            let input_price = parse_per_token_to_per_million(&entry["pricing"]["prompt"]);
            // OpenAI/OpenRouter-style Jina model JSON reports `"0"` for output on
            // embeddings, rerankers, and some vision/reader models without stating an
            // explicit free-output policy; preserve zero/non-positive values as unknown.
            let output_price = parse_per_token_to_per_million(&entry["pricing"]["completion"]);
            let (price_currency, price_unit) = if input_price.is_some() || output_price.is_some() {
                (Some("USD".into()), Some("per_million_tokens".into()))
            } else {
                (None, None)
            };
            (input_price, output_price, price_currency, price_unit)
        } else {
            (None, None, None, None)
        };

        models.push(ScrapedModel {
            id,
            provider: "jina".into(),
            display_name,
            context_window,
            max_output_tokens,
            input_price,
            input_price_candidates: Vec::new(),
            output_price,
            price_currency,
            price_unit,
            source_url: source_url.into(),
        });
    }

    Ok(models)
}

fn has_nonzero_or_unparsed_charge(val: &serde_json::Value) -> bool {
    match val {
        serde_json::Value::Null => false,
        serde_json::Value::String(s) => match s.trim().parse::<f64>() {
            Ok(v) => !(v.is_finite() && v == 0.0),
            Err(_) => !s.trim().is_empty(),
        },
        serde_json::Value::Number(n) => match n.as_f64() {
            Some(v) => !(v.is_finite() && v == 0.0),
            None => true,
        },
        _ => true,
    }
}

fn parse_per_token_to_per_million(val: &serde_json::Value) -> Option<f64> {
    let raw = match val {
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok()?,
        serde_json::Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let per_million = (raw * 1_000_000.0 * 1_000_000.0).round() / 1_000_000.0;
    Some(per_million)
}

fn flush_jina_llms_model(
    current: &mut Option<(String, Option<u64>)>,
    out: &mut Vec<ScrapedModel>,
    seen: &mut HashSet<String>,
    source_url: &str,
) {
    if let Some((id, context_window)) = current.take()
        && seen.insert(id.clone())
    {
        out.push(ScrapedModel {
            id,
            provider: "jina".into(),
            context_window,
            source_url: source_url.into(),
            ..Default::default()
        });
    }
}

fn extract_jina_llms_models(body: &str, source_url: &str) -> Vec<ScrapedModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut current: Option<(String, Option<u64>)> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("### ") {
            flush_jina_llms_model(&mut current, &mut models, &mut seen, source_url);
            let id = heading.trim().to_ascii_lowercase();
            if is_jina_model_id(&id) {
                current = Some((id, None));
            }
        } else if let Some((_, ref mut ctx)) = current
            && let Some(rest) = trimmed.strip_prefix("- Context:")
        {
            *ctx = parse_jina_context_tokens(rest);
        }
    }
    flush_jina_llms_model(&mut current, &mut models, &mut seen, source_url);
    models
}

fn is_jina_model_id(id: &str) -> bool {
    (id.starts_with("jina-") || id.starts_with("readerlm-") || id.starts_with("reader-lm-"))
        && !id.ends_with("-latest")
        && !matches!(
            id,
            "jina-ai"
                | "jina-api"
                | "jina-docs"
                | "jina-sdk"
                | "jina-cli"
                | "jina-cloud"
                | "jina-embeddings"
                | "jina-reranker"
        )
}

fn parse_jina_context_tokens(text: &str) -> Option<u64> {
    let token = text.split_whitespace().next()?;
    let lower = token.to_ascii_lowercase();
    if let Some(num) = lower.strip_suffix('k') {
        return num.replace(',', "").parse::<u64>().ok().map(|v| v * 1_000);
    }
    lower.replace(',', "").parse::<u64>().ok()
}

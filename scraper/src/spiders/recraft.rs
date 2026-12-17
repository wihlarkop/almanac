use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_markdown_models, extract_model_ids};
use anyhow::Result;
use std::collections::HashSet;

const AGENTS_MD_URL: &str = "https://www.recraft.ai/docs/api-reference/agents.md";
const MODELS_OVERVIEW_MD_URL: &str = "https://www.recraft.ai/docs/api-reference/models/overview.md";

pub struct RecraftSpider;

/// Normalizes a Recraft API model token (e.g. `recraftv4_1_pro` -> `recraft-v4.1-pro`)
/// while preserving minor version dots and skipping `_raster` routing aliases.
fn normalize_recraft_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches('.').to_ascii_lowercase();
    if trimmed.ends_with("_raster") || trimmed.ends_with("-raster") {
        return None;
    }

    let Some(version_rest) = trimmed
        .strip_prefix("recraftv")
        .or_else(|| trimmed.strip_prefix("recraft-v"))
    else {
        return None;
    };

    if !version_rest
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_digit())
    {
        return None;
    }

    // Separate leading major version digits (`4` in `4_1_pro`), then convert a
    // single numeric minor-version segment (`_1` -> `.1`) while turning remaining `_` into `-`.
    let major_end = version_rest
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(version_rest.len());
    let major = &version_rest[..major_end];
    let after_major = &version_rest[major_end..];

    let formatted_rest = if let Some(minor_and_tail) = after_major
        .strip_prefix('_')
        .or_else(|| after_major.strip_prefix('.'))
        && minor_and_tail
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_digit())
    {
        let minor_end = minor_and_tail
            .bytes()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(minor_and_tail.len());
        let minor = &minor_and_tail[..minor_end];
        let tail = minor_and_tail[minor_end..].replace('_', "-");
        format!("{major}.{minor}{tail}")
    } else {
        format!("{major}{}", after_major.replace('_', "-"))
    };

    let normalized = format!("recraft-v{formatted_rest}");
    if normalized.ends_with("-latest")
        || matches!(
            normalized.as_str(),
            "recraft-ai" | "recraft-api" | "recraft-docs" | "recraft-sdk"
        )
    {
        return None;
    }

    if normalized
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
    {
        Some(normalized)
    } else {
        None
    }
}

fn parse_recraft_usd_price(cell: &str) -> Option<f64> {
    let parts: Vec<&str> = cell.split_whitespace().collect();
    if parts.len() != 2 || parts[1] != "USD" {
        return None;
    }
    parts[0]
        .parse::<f64>()
        .ok()
        .filter(|&p| p.is_finite() && p > 0.0)
}

/// Parses rows of the `agents.md` Markdown models table:
/// `| `recraftv4_1` (default) | Raster 1K | 0.035 USD | 10,000 |`
fn extract_agents_table(
    body: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
) -> Vec<ScrapedModel> {
    let mut models = Vec::new();
    let mut pending_header: Option<Vec<String>> = None;
    let mut active_cols: Option<(usize, usize)> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            pending_header = None;
            active_cols = None;
            continue;
        }
        let cols: Vec<&str> = trimmed
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if !cols.is_empty()
            && cols.iter().all(|c| {
                !c.is_empty()
                    && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                    && c.contains('-')
            })
        {
            if let Some(headers) = pending_header.take()
                && headers.len() == cols.len()
            {
                let model_col = headers.iter().position(|h| h == "model" || h == "`model`");
                let price_col = headers.iter().position(|h| h == "price");
                active_cols = model_col.zip(price_col);
            } else {
                active_cols = None;
            }
            continue;
        }

        if let Some((model_col, price_col)) = active_cols {
            let Some(first_col) = cols.get(model_col) else {
                continue;
            };
            let Some(start) = first_col.find('`') else {
                continue;
            };
            let rest = &first_col[start + 1..];
            let Some(end) = rest.find('`') else {
                continue;
            };
            let raw_id = &rest[..end];
            let Some(id) = normalize_recraft_id(raw_id) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let price = cols
                .get(price_col)
                .and_then(|cell| parse_recraft_usd_price(cell));

            models.push(ScrapedModel {
                id,
                provider: "recraft".into(),
                input_price: price,
                price_currency: price.map(|_| "USD".into()),
                price_unit: price.map(|_| "per_image".into()),
                source_url: source_url.into(),
                ..Default::default()
            });
        } else {
            pending_header = Some(
                cols.into_iter()
                    .map(|c| c.trim().to_ascii_lowercase())
                    .collect(),
            );
        }
    }
    models
}

impl Spider for RecraftSpider {
    fn name(&self) -> &str {
        "recraft"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![AGENTS_MD_URL.into(), MODELS_OVERVIEW_MD_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = extract_agents_table(res.body, res.url, &mut seen);

        for mut m in extract_model_ids(res.body, "recraft", res.url)
            .into_iter()
            .chain(extract_markdown_models(
                res.body,
                "recraft",
                res.url,
                &["recraftv", "recraft-v"],
            ))
        {
            if let Some(id) = normalize_recraft_id(&m.id)
                && seen.insert(id.clone())
            {
                m.id = id;
                models.push(m);
            }
        }

        for raw in res.body.split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '`' | '*' | '|' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | '<' | '>'
                )
        }) {
            let candidate = raw.trim_matches(|c: char| {
                !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.'
            });
            if let Some(id) = normalize_recraft_id(candidate)
                && seen.insert(id.clone())
            {
                models.push(ScrapedModel {
                    id,
                    provider: "recraft".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

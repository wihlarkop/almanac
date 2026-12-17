use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use scraper::{Html, Selector};

pub struct CloudflareSpider;

impl Spider for CloudflareSpider {
    fn name(&self) -> &str {
        "cloudflare"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://developers.cloudflare.com/workers-ai/models/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        let doc = Html::parse_document(res.body);

        // Structured model cards on Workers AI docs explicitly record `data-model-author="Cloudflare"`
        // and `data-model-id="@cf/cloudflare/<slug>"`. Parse those first so third-party hosted
        // models on Workers AI (`@cf/meta/*`, `@cf/deepseek-ai/*`, etc.) are never admitted.
        let card_sel = Selector::parse("div[data-models-cell]").unwrap();
        for el in doc.select(&card_sel) {
            let author = el.value().attr("data-model-author").unwrap_or("").trim();
            let raw_id = el.value().attr("data-model-id").unwrap_or("").trim();
            let is_cloudflare_author = author.eq_ignore_ascii_case("cloudflare")
                || raw_id.to_ascii_lowercase().starts_with("@cf/cloudflare/");
            if !is_cloudflare_author {
                continue;
            }
            if let Some(id) = normalize_clef_candidate(raw_id)
                && seen.insert(id.clone())
            {
                let context_window = el
                    .value()
                    .attr("data-model-context")
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|&n| n > 0);
                models.push(ScrapedModel {
                    id,
                    provider: "cloudflare".into(),
                    display_name: None,
                    context_window,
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

        for mut model in extract_model_ids(res.body, "cloudflare", res.url) {
            if let Some(canonical) = normalize_clef_candidate(&model.id)
                && seen.insert(canonical.clone())
            {
                model.id = canonical;
                models.push(model);
            }
        }

        // Workers AI docs reference first-party decision models as `@cf/cloudflare/clef*`
        // or bare `clef*`. Normalize all `clef*` references strictly to canonical
        // `cf-cloudflare-clef*` IDs (matching `aliases.yaml` and `models/cloudflare/`)
        // so conflicting bare `clef*` candidates are never emitted.
        let code_sel = Selector::parse("code, pre").unwrap();
        for el in doc.select(&code_sel) {
            let text = el.text().collect::<String>();
            collect_clef_tokens(&text, res.url, &mut seen, &mut models);
        }

        let link_sel = Selector::parse("a").unwrap();
        for el in doc.select(&link_sel) {
            let text = el.text().collect::<Vec<_>>().join(" ");
            collect_clef_tokens(&text, res.url, &mut seen, &mut models);
            if let Some(href) = el.value().attr("href") {
                collect_clef_tokens(href, res.url, &mut seen, &mut models);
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

fn is_clean_clef_slug(id: &str) -> bool {
    id == "clef" || id.starts_with("clef-")
}

fn normalize_clef_candidate(token: &str) -> Option<String> {
    let trimmed = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '@' && c != '/');
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("@cf/cloudflare/").or_else(|| {
        lower
            .find("/@cf/cloudflare/")
            .map(|idx| &lower[idx + "/@cf/cloudflare/".len()..])
    }) {
        let slug = rest.split(['/', '?', '#']).next().unwrap_or("");
        if !slug.is_empty() {
            let canonical = format!("cf-cloudflare-{slug}");
            if is_valid_catalog_id(&canonical) {
                return Some(canonical);
            }
        }
        return None;
    }

    if let Some(rest) = lower.strip_prefix("/workers-ai/models/").or_else(|| {
        lower
            .find("/workers-ai/models/")
            .map(|idx| &lower[idx + "/workers-ai/models/".len()..])
    }) {
        let slug = rest.split(['/', '?', '#']).next().unwrap_or("");
        if is_clean_clef_slug(slug) || slug == "clairic" || slug == "clairic-flash" {
            let canonical = format!("cf-cloudflare-{slug}");
            if is_valid_catalog_id(&canonical) {
                return Some(canonical);
            }
        }
        return None;
    }

    if is_clean_clef_slug(&lower) {
        let canonical = format!("cf-cloudflare-{lower}");
        if is_valid_catalog_id(&canonical) {
            return Some(canonical);
        }
        return None;
    }

    if lower
        .strip_prefix("cf-cloudflare-")
        .is_some_and(|slug| !slug.is_empty())
        && is_valid_catalog_id(&lower)
    {
        return Some(lower);
    }

    None
}

fn collect_clef_tokens(
    input: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
    out: &mut Vec<ScrapedModel>,
) {
    for token in input.split_whitespace() {
        if let Some(id) = normalize_clef_candidate(token)
            && seen.insert(id.clone())
        {
            out.push(ScrapedModel {
                id,
                provider: "cloudflare".into(),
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
    }
}

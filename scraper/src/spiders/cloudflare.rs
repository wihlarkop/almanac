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

        for mut model in extract_model_ids(res.body, "cloudflare", res.url) {
            model.id = model.id.to_ascii_lowercase();
            if is_first_party_clef_id(&model.id) && seen.insert(model.id.clone()) {
                models.push(model);
            }
        }

        // Workers AI docs reference first-party decision models as `@cf/cloudflare/clef*`,
        // which `extract_model_ids` skips because of `@` and `/`. Normalize strictly
        // `@cf/cloudflare/clef*` references into catalog IDs (`cf-cloudflare-clef*`) and
        // never retain third-party `@cf/meta/*` or other hosted models.
        let doc = Html::parse_document(res.body);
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

fn is_first_party_clef_id(id: &str) -> bool {
    is_valid_catalog_id(id)
        && (is_clean_clef_slug(id)
            || id
                .strip_prefix("cf-cloudflare-")
                .is_some_and(|slug| !slug.is_empty()))
}

fn normalize_clef_candidate(token: &str) -> Option<String> {
    let trimmed = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '@');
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

    if is_first_party_clef_id(&lower) {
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

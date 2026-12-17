use std::collections::HashSet;

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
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
        // and `data-model-id="@cf/cloudflare/<slug>"`. Reject contradictory author metadata and
        // never treat hosting platform (`Workers AI`) or bare tokens as ownership proof.
        let card_sel = Selector::parse("div[data-models-cell]").unwrap();
        let mut has_structured_cells = false;
        for el in doc.select(&card_sel) {
            has_structured_cells = true;
            let author = el.value().attr("data-model-author").unwrap_or("").trim();
            let facet_authors = el.value().attr("data-facet-authors").unwrap_or("").trim();
            if has_contradictory_author(author) || has_contradictory_author(facet_authors) {
                continue;
            }
            let author_is_cloudflare = author.eq_ignore_ascii_case("cloudflare")
                || facet_authors.eq_ignore_ascii_case("cloudflare");
            if !author_is_cloudflare {
                continue;
            }

            let raw_id = el
                .value()
                .attr("data-model-id")
                .or_else(|| el.value().attr("data-name"))
                .unwrap_or("")
                .trim();
            let Some(id) = parse_explicit_cloudflare_id(raw_id) else {
                continue;
            };
            if seen.insert(id.clone()) {
                let display_name = el
                    .value()
                    .attr("data-model-label")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                let context_window = el
                    .value()
                    .attr("data-model-context")
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|&n| n > 0);
                models.push(ScrapedModel {
                    id,
                    provider: "cloudflare".into(),
                    display_name,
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

        // Only when structured model cards are absent (for example a Markdown or code reference),
        // admit explicit `@cf/cloudflare/<slug>` or canonical `cf-cloudflare-<slug>` declarations in
        // `<code>`/`<pre>` elements. Never normalize bare tokens, prose, `<a>` text, or doc URLs.
        if !has_structured_cells {
            let code_sel = Selector::parse("code, pre").unwrap();
            for el in doc.select(&code_sel) {
                let text = el.text().collect::<String>();
                if text_mentions_third_party_author(&text) {
                    continue;
                }
                collect_explicit_cloudflare_tokens(&text, res.url, &mut seen, &mut models);
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn has_contradictory_author(attr: &str) -> bool {
    let trimmed = attr.trim();
    !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("cloudflare")
}

fn text_mentions_third_party_author(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "openai",
        "anthropic",
        "meta-llama",
        "deepseek-ai",
        "mistral",
        "google",
        "qwen",
        "bytedance",
        "stabilityai",
        "huggingface",
        "baai",
        "microsoft",
        "@cf/meta/",
        "@cf/openai/",
        "@cf/deepseek-ai/",
        "@cf/google/",
        "@cf/mistral/",
        "@cf/qwen/",
        "@cf/baai/",
        "@cf/bytedance/",
        "@cf/stabilityai/",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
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

fn is_valid_cloudflare_slug(slug: &str) -> bool {
    if slug.is_empty()
        || !slug.chars().any(|c| c.is_ascii_alphabetic())
        || slug.contains('/')
        || !is_valid_catalog_id(slug)
    {
        return false;
    }
    if matches!(
        slug,
        "models"
            | "model"
            | "workers-ai"
            | "docs"
            | "overview"
            | "api"
            | "sdk"
            | "pricing"
            | "changelog"
            | "vision"
            | "streaming"
            | "json-mode"
            | "tool-calling"
            | "function-calling"
            | "batch"
            | "lora"
            | "endpoints"
            | "endpoint"
            | "capabilities"
            | "zero-data-retention"
            | "text-generation"
            | "embeddings"
            | "automatic-speech-recognition"
    ) {
        return false;
    }
    ![
        "-docs",
        "-api",
        "-guide",
        "-overview",
        "-pricing",
        "-endpoint",
        "-endpoints",
        "-sdk",
        "-tutorial",
        "-capability",
        "-capabilities",
    ]
    .iter()
    .any(|suffix| slug.ends_with(suffix))
}

/// Accepts only explicit namespace-qualified Cloudflare model declarations
/// (`@cf/cloudflare/<slug>` or canonical `cf-cloudflare-<slug>`).
fn parse_explicit_cloudflare_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches(|c: char| {
        !c.is_ascii_alphanumeric() && c != '@' && c != '/' && c != '-' && c != '.'
    });
    let lower = trimmed.to_ascii_lowercase();

    if let Some(rest) = lower.strip_prefix("@cf/cloudflare/").or_else(|| {
        lower
            .find("/ai/run/@cf/cloudflare/")
            .map(|idx| &lower[idx + "/ai/run/@cf/cloudflare/".len()..])
    }) {
        let slug = rest.trim_end_matches('/');
        if !is_valid_cloudflare_slug(slug) {
            return None;
        }
        let canonical = format!("cf-cloudflare-{slug}");
        return is_valid_catalog_id(&canonical).then_some(canonical);
    }

    if let Some(slug) = lower.strip_prefix("cf-cloudflare-") {
        if !is_valid_cloudflare_slug(slug) {
            return None;
        }
        return is_valid_catalog_id(&lower).then_some(lower);
    }

    None
}

fn collect_explicit_cloudflare_tokens(
    input: &str,
    source_url: &str,
    seen: &mut HashSet<String>,
    out: &mut Vec<ScrapedModel>,
) {
    for token in input.split_whitespace() {
        if let Some(id) = parse_explicit_cloudflare_id(token)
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

use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use std::collections::HashSet;

pub struct PerplexitySpider;

impl Spider for PerplexitySpider {
    fn name(&self) -> &str {
        "perplexity"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.perplexity.ai/llms.txt".into(),
            "https://docs.perplexity.ai/guides/model-cards".into(),
            "https://docs.perplexity.ai/docs/getting-started/pricing".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for m in extract_model_ids(res.body, "perplexity", res.url) {
            if is_perplexity_model_id(&m.id) && seen.insert(m.id.clone()) {
                models.push(m);
            }
        }

        // Also scan plain-text / Markdown tokens (e.g. llms.txt) for sonar* and pplx-decider-*.
        for raw in res.body.split_whitespace() {
            let token =
                raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.');
            if is_perplexity_model_id(token)
                && (token == "sonar" || looks_like_model_id(token))
                && seen.insert(token.to_string())
            {
                models.push(ScrapedModel {
                    id: token.to_string(),
                    provider: "perplexity".into(),
                    source_url: res.url.into(),
                    ..Default::default()
                });
            }
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn is_perplexity_model_id(id: &str) -> bool {
    !id.ends_with("-latest")
        && (id == "sonar" || id.starts_with("sonar-") || id.starts_with("pplx-decider-"))
}

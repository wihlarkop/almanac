use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{extract_model_ids, looks_like_model_id};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

pub struct AmazonSpider;

impl Spider for AmazonSpider {
    fn name(&self) -> &str {
        "amazon"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![
            "https://docs.aws.amazon.com/bedrock/latest/userguide/models-supported.html".into(),
            "https://docs.aws.amazon.com/nova/latest/userguide/what-is-nova.html".into(),
            "https://docs.aws.amazon.com/bedrock/latest/userguide/model-lifecycle.html".into(),
        ]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut seen = HashSet::new();
        let mut models = Vec::new();

        for mut m in extract_model_ids(res.body, "amazon", res.url) {
            if m.id.starts_with("amazon.") && seen.insert(m.id.clone()) {
                models.push(m);
            } else {
                let _ = &mut m;
            }
        }

        // Bedrock tables often include version suffixes like `amazon.nova-2-lite-v1:0`,
        // which `looks_like_model_id` rejects because of `:`. Strip the `:N` suffix so
        // first-party Amazon Bedrock IDs are still captured.
        let doc = Html::parse_document(res.body);
        if let Ok(sel) = Selector::parse("code, pre, td") {
            for el in doc.select(&sel) {
                let text: String = el.text().collect();
                for token in text.split_whitespace() {
                    let trimmed = token.trim_matches(|c: char| !c.is_alphanumeric() && c != ':');
                    let base = trimmed.split(':').next().unwrap_or("");
                    if base.starts_with("amazon.")
                        && looks_like_model_id(base)
                        && seen.insert(base.to_string())
                    {
                        models.push(ScrapedModel {
                            id: base.to_string(),
                            provider: "amazon".into(),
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

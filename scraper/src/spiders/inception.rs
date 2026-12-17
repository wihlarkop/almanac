use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::extract_model_ids;
use anyhow::Result;
use scraper::{Html, Selector};

pub struct InceptionSpider;

impl Spider for InceptionSpider {
    fn name(&self) -> &str {
        "inception"
    }

    fn start_urls(&self) -> Vec<String> {
        vec!["https://docs.inceptionlabs.ai/".into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let mut models = extract_model_ids(res.body, "inception", res.url);
        // Inception Labs model IDs: bare `mercury` + `mercury-*` (including `mercury-decide`).
        models.retain(|m| {
            (m.id == "mercury" || m.id.starts_with("mercury-")) && !m.id.ends_with("-latest")
        });

        if !models.iter().any(|m| m.id == "mercury") && has_bare_mercury(res.body) {
            models.push(ScrapedModel {
                id: "mercury".into(),
                provider: "inception".into(),
                source_url: res.url.into(),
                ..Default::default()
            });
        }

        Ok(SpiderOutput::new().items(models))
    }
}

fn has_bare_mercury(html: &str) -> bool {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("code, pre").unwrap();
    doc.select(&sel).any(|el| {
        el.text()
            .collect::<String>()
            .split_whitespace()
            .any(|tok| tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == "mercury")
    })
}

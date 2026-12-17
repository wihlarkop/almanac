use crate::model::ScrapedModel;
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use crate::spiders::doc_page::{
    extract_llms_txt_follow_links, extract_markdown_models, extract_model_ids,
};
use anyhow::Result;
use scraper::{Html, Selector};
use std::collections::HashSet;

const MODELS_MD_URL: &str = "https://developers.openai.com/api/docs/models.md";
const LLMS_TXT_URL: &str = "https://developers.openai.com/llms.txt";

const OPENAI_PREFIXES: &[&str] = &[
    "gpt-",
    "o1-",
    "o3-",
    "o4-",
    "chatgpt-",
    "dall-e-",
    "whisper-",
    "tts-",
    "text-embedding-",
    "sora-",
    "codex-",
];

pub struct OpenAiSpider;

impl Spider for OpenAiSpider {
    fn name(&self) -> &str {
        "openai"
    }

    fn start_urls(&self) -> Vec<String> {
        vec![MODELS_MD_URL.into(), LLMS_TXT_URL.into()]
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let trimmed_url = res.url.trim_end_matches('/');
        let is_html = is_html_document(res.body);

        let mut seen = HashSet::new();
        let mut items = Vec::new();

        if !is_html {
            for m in extract_markdown_models(res.body, "openai", res.url, &[]) {
                if is_openai_model_id(&m.id) && seen.insert(m.id.clone()) {
                    items.push(m);
                }
            }
            for bare in ["o1", "o3", "o4"] {
                let backticked = format!("`{bare}`");
                if res.body.contains(&backticked) && seen.insert(bare.to_string()) {
                    items.push(bare_model(bare, res.url));
                }
            }
        } else {
            let doc = Html::parse_document(res.body);
            let code_sel = Selector::parse("code").unwrap();
            for el in doc.select(&code_sel) {
                let tok = el.text().collect::<String>();
                let tok = tok.trim();
                if matches!(tok, "o1" | "o3" | "o4") && seen.insert(tok.to_string()) {
                    items.push(bare_model(tok, res.url));
                }
            }
        }

        for m in extract_model_ids(res.body, "openai", res.url) {
            if is_openai_model_id(&m.id) && seen.insert(m.id.clone()) {
                items.push(m);
            }
        }

        let mut follow_urls = Vec::new();
        if trimmed_url == LLMS_TXT_URL {
            for url in extract_llms_txt_follow_links(
                res.body,
                res.url,
                &["/api/docs/guides/decisions.md"],
                1,
            ) {
                if !follow_urls.contains(&url) {
                    follow_urls.push(url);
                }
            }
            for url in extract_llms_txt_follow_links(res.body, res.url, &["/api/docs/models/"], 10)
            {
                if follow_urls.len() >= 8 {
                    break;
                }
                if url != MODELS_MD_URL && url.ends_with(".md") && !follow_urls.contains(&url) {
                    follow_urls.push(url);
                }
            }
        } else if trimmed_url == MODELS_MD_URL {
            for url in extract_llms_txt_follow_links(res.body, res.url, &["/api/docs/models/"], 12)
            {
                if follow_urls.len() >= 8 {
                    break;
                }
                if url != MODELS_MD_URL && url.ends_with(".md") && !follow_urls.contains(&url) {
                    follow_urls.push(url);
                }
            }
        }

        Ok(SpiderOutput { items, follow_urls })
    }
}

fn bare_model(id: &str, source_url: &str) -> ScrapedModel {
    ScrapedModel {
        id: id.into(),
        provider: "openai".into(),
        source_url: source_url.into(),
        ..Default::default()
    }
}

fn is_html_document(body: &str) -> bool {
    let head = body.trim_start();
    head.starts_with("<!") || head.starts_with("<html") || head.starts_with("<HTML")
}

fn is_openai_model_id(id: &str) -> bool {
    if id.starts_with("openai.")
        || id.ends_with("-latest")
        || id.ends_with("-class")
        || id.ends_with('.')
        || id.ends_with('-')
        || id.ends_with('_')
    {
        return false;
    }
    matches!(id, "o1" | "o3" | "o4") || OPENAI_PREFIXES.iter().any(|p| id.starts_with(p))
}

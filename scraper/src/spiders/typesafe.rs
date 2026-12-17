use crate::adapters::structured_json::TypeSafePublicApiAdapter;
use crate::model::ScrapedModel;
use crate::sources::{ProviderSourceAdapter, SourceDescriptor, SourceResponse};
use crate::spider::{HtmlResponse, Spider, SpiderOutput};
use anyhow::Result;

pub struct TypeSafeSpider;

impl TypeSafeSpider {
    fn adapter() -> TypeSafePublicApiAdapter {
        TypeSafePublicApiAdapter::new()
    }

    fn matching_source<'a>(
        sources: &'a [SourceDescriptor],
        url: &str,
    ) -> Option<&'a SourceDescriptor> {
        sources
            .iter()
            .find(|source| source.url == url)
            .or_else(|| sources.iter().find(|source| source.is_active()))
            .or_else(|| sources.first())
    }
}

impl Spider for TypeSafeSpider {
    fn name(&self) -> &str {
        "typesafe"
    }

    fn start_urls(&self) -> Vec<String> {
        Self::adapter()
            .sources()
            .into_iter()
            .filter(|source| source.is_active())
            .map(|source| source.url)
            .collect()
    }

    async fn scrape(&self, res: &HtmlResponse<'_>) -> Result<SpiderOutput> {
        let adapter = Self::adapter();
        let sources = adapter.sources();
        let Some(source) = Self::matching_source(&sources, res.url) else {
            return Ok(SpiderOutput::new());
        };

        let source_res = SourceResponse {
            source,
            requested_url: res.url,
            final_url: res.url,
            status_code: 200,
            content_type: None,
            body: res.body,
            retrieved_at: "",
            from_conditional_cache: false,
        };

        let output = adapter.extract(&source_res).await?;
        let items = output
            .observations
            .into_iter()
            .map(|bundle| ScrapedModel {
                id: bundle.model_id,
                provider: bundle.provider,
                display_name: bundle
                    .display_name
                    .and_then(|field| field.state.into_known()),
                context_window: bundle
                    .context_window
                    .and_then(|field| field.state.into_known()),
                max_output_tokens: bundle
                    .max_output_tokens
                    .and_then(|field| field.state.into_known()),
                input_price: None,
                input_price_candidates: Vec::new(),
                output_price: None,
                price_currency: None,
                price_unit: None,
                source_url: bundle.source_url,
            })
            .collect();

        Ok(SpiderOutput {
            items,
            follow_urls: output.follow_urls,
        })
    }
}

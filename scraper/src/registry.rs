use crate::adapters::feeds::ChangelogFeedAdapter;
use crate::adapters::legacy::LegacySpiderAdapter;
use crate::adapters::structured_docs::{
    AnthropicDocsAdapter, GoogleGeminiDocsAdapter, MistralDocsAdapter,
};
use crate::engine::{CrawlLimits, RunReceipt, run_provider_adapter, run_spider_receipt};
use crate::http_cache::ConditionalCache;
use crate::observation::ModelObservationBundle;
use crate::sources::{
    ProviderMultiSourceReceipt, ProviderSourceAdapter, SourceDescriptor, SourceExtractionOutput,
    SourceResponse,
};
use crate::spiders::{
    alibaba::AlibabaSpider, anthropic::AnthropicSpider, bytedance::ByteDanceSpider,
    cartesia::CartesiaSpider, cohere::CohereSpider, deepgram::DeepgramSpider,
    deepseek::DeepSeekSpider, doc_page::DocPageSpider, elevenlabs::ElevenLabsSpider,
    google::GoogleSpider, heygen::HeyGenSpider, ideogram::IdeogramSpider,
    inception::InceptionSpider, leonardo::LeonardoSpider, luma::LumaSpider, meta::MetaSpider,
    microsoft::MicrosoftSpider, mistral::MistralSpider, moonshot::MoonshotSpider,
    openai::OpenAiSpider, perplexity::PerplexitySpider, voyageai::VoyageAiSpider, xai::XaiSpider,
    xiaomi::XiaomiSpider, zai::ZaiSpider,
};
use anyhow::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationKind {
    Custom,
    Generic,
    None,
}

impl RegistrationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Generic => "generic",
            Self::None => "none",
        }
    }
}

/// Multi-source adapter availability for a provider ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdapterAvailability {
    LegacyOnly,
    MultiSourceProofAndLegacy,
    Unregistered,
}

impl AdapterAvailability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LegacyOnly => "legacy_only",
            Self::MultiSourceProofAndLegacy => "multi_source_proof_and_legacy",
            Self::Unregistered => "unregistered",
        }
    }
}

macro_rules! custom_spiders {
    ($($id:literal => $spider:expr),* $(,)?) => {
        /// Custom-spider provider IDs in sequential execution order.
        pub const CUSTOM_PROVIDER_IDS: &[&str] = &[$($id),*];

        async fn run_custom_spider(id: &str, limits: &CrawlLimits) -> Option<Result<RunReceipt>> {
            match id {
                $(
                    $id => Some(run_spider_receipt($spider, limits.clone()).await),
                )*
                _ => None,
            }
        }

        async fn run_custom_spider_v2(
            id: &str,
            limits: &CrawlLimits,
            cache: Option<&dyn ConditionalCache>,
        ) -> Option<Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)>> {
            match id {
                $(
                    $id => Some(
                        run_provider_adapter(&LegacySpiderAdapter::new($spider), limits.clone(), cache)
                            .await,
                    ),
                )*
                _ => None,
            }
        }

        fn custom_spider_source_descriptors(id: &str) -> Option<Vec<SourceDescriptor>> {
            match id {
                $(
                    $id => Some(LegacySpiderAdapter::new($spider).sources()),
                )*
                _ => None,
            }
        }

        async fn extract_custom_spider_source(
            id: &str,
            response: &SourceResponse<'_>,
        ) -> Option<Result<SourceExtractionOutput>> {
            match id {
                $(
                    $id => Some(LegacySpiderAdapter::new($spider).extract(response).await),
                )*
                _ => None,
            }
        }
    };
}

custom_spiders!(
    "anthropic" => AnthropicSpider,
    "google" => GoogleSpider,
    "mistral" => MistralSpider,
    "openai" => OpenAiSpider,
    "cohere" => CohereSpider,
    "deepseek" => DeepSeekSpider,
    "xai" => XaiSpider,
    "alibaba" => AlibabaSpider,
    "moonshot" => MoonshotSpider,
    "meta" => MetaSpider,
    "perplexity" => PerplexitySpider,
    "elevenlabs" => ElevenLabsSpider,
    "luma" => LumaSpider,
    "leonardo" => LeonardoSpider,
    "voyageai" => VoyageAiSpider,
    "zai" => ZaiSpider,
    "microsoft" => MicrosoftSpider,
    "inception" => InceptionSpider,
    "xiaomi" => XiaomiSpider,
    "bytedance" => ByteDanceSpider,
    "cartesia" => CartesiaSpider,
    "heygen" => HeyGenSpider,
    "ideogram" => IdeogramSpider,
    "deepgram" => DeepgramSpider,
);

/// Simple providers: scraped with a single public docs URL, no custom logic.
/// Model IDs are extracted from <code> elements via the generic heuristic.
pub const SIMPLE_PROVIDERS: &[(&str, &str)] = &[
    // Adobe Firefly — static HTML docs
    (
        "adobe",
        "https://developer.adobe.com/firefly-api/docs/guides/models/",
    ),
    // AI21 Labs — Mintlify static docs
    ("ai21", "https://docs.ai21.com/docs/overview"),
    // Amazon Bedrock — AWS static docs page with full model table
    (
        "amazon",
        "https://docs.aws.amazon.com/bedrock/latest/userguide/models-supported.html",
    ),
    // AssemblyAI — static docs
    ("assemblyai", "https://www.assemblyai.com/docs/models"),
    // Baidu ERNIE — Qianfan platform docs
    (
        "baidu",
        "https://qianfan.cloud.baidu.com/doc/WENXINWORKSHOP/s/Nlks5zkzu",
    ),
    // Black Forest Labs — FLUX model docs
    ("bfl", "https://docs.bfl.ml/"),
    // IBM Granite — Watson X docs with model list
    (
        "ibm",
        "https://www.ibm.com/docs/en/watsonx/saas?topic=solutions-supported-foundation-models",
    ),
    // Inflection — developer portal (Mintlify)
    (
        "inflection",
        "https://developers.inflection.ai/docs/introduction",
    ),
    // Inworld — static docs
    ("inworld", "https://docs.inworld.ai/docs/tutorial-text/v2/"),
    // Jina AI — models landing page
    ("jina", "https://jina.ai/models/"),
    // Lightricks LTX — static docs
    ("lightricks", "https://docs.ltx.video/"),
    // LMNT — static developer docs
    ("lmnt", "https://docs.lmnt.com/"),
    // Meshy — 3D model static docs
    ("meshy", "https://docs.meshy.ai/"),
    // MiniMax — platform docs
    (
        "minimax",
        "https://platform.minimaxi.com/document/model-introduction",
    ),
    // Naver HyperCLOVA — CLOVA Studio docs
    ("naver", "https://clovastudio.stream.naver.com/docs"),
    // Nomic — static docs (embed models)
    (
        "nomic",
        "https://docs.nomic.ai/reference/endpoints/nomic-embed-text",
    ),
    // NVIDIA NIM — supported models static page
    (
        "nvidia",
        "https://docs.nvidia.com/nim/large-language-models/latest/supported-models.html",
    ),
    // PixVerse — API docs
    ("pixverse", "https://docs.pixverse.ai/"),
    // PlayHT — static API docs (Mintlify)
    ("playht", "https://docs.play.ai/documentation/rest-api"),
    // Recraft — static developer docs
    ("recraft", "https://www.recraft.ai/docs"),
    // Reka — static docs
    ("reka", "https://docs.reka.ai/"),
    // Runway — static developer docs
    ("runway", "https://docs.runwayml.com/"),
    // Stability AI — static API reference
    (
        "stabilityai",
        "https://platform.stability.ai/docs/api-reference",
    ),
    // StepFun — platform docs
    (
        "stepfun",
        "https://platform.stepfun.com/docs/overview/concept",
    ),
    // Tencent Hunyuan — cloud docs
    (
        "tencent",
        "https://cloud.tencent.com/document/product/1729/104753",
    ),
    // Tripo 3D — static docs
    ("tripo", "https://platform.tripo3d.ai/docs"),
    // Upstage Solar — Mintlify static docs
    (
        "upstage",
        "https://developers.upstage.ai/docs/apis/model-overview",
    ),
    // Vidu — video gen docs
    ("vidu", "https://platform.vidu.studio/docs"),
    // Writer Palmyra — static dev docs
    ("writer", "https://dev.writer.com/api-guides/models"),
    // Yi / 01.AI — developer platform docs
    ("yi", "https://platform.lingyiwanwu.com/docs"),
];

pub fn registration_kind(id: &str) -> RegistrationKind {
    if CUSTOM_PROVIDER_IDS.contains(&id) {
        RegistrationKind::Custom
    } else if SIMPLE_PROVIDERS.iter().any(|&(name, _)| name == id) {
        RegistrationKind::Generic
    } else {
        RegistrationKind::None
    }
}

pub fn registered_providers() -> impl Iterator<Item = (&'static str, &'static str)> {
    CUSTOM_PROVIDER_IDS
        .iter()
        .map(|&id| (id, RegistrationKind::Custom.as_str()))
        .chain(
            SIMPLE_PROVIDERS
                .iter()
                .map(|&(id, _)| (id, RegistrationKind::Generic.as_str())),
        )
}

pub async fn run_registered_spider(id: &str, limits: CrawlLimits) -> Option<Result<RunReceipt>> {
    if let Some(receipt) = run_custom_spider(id, &limits).await {
        return Some(receipt);
    }

    let (provider, start_url) = SIMPLE_PROVIDERS
        .iter()
        .copied()
        .find(|&(name, _)| name == id)?;
    Some(
        run_spider_receipt(
            DocPageSpider {
                provider,
                start_url,
            },
            limits,
        )
        .await,
    )
}

/// Reports whether a provider ID has legacy-only, proof+legacy, or no adapter coverage.
pub fn adapter_availability(id: &str) -> AdapterAvailability {
    if matches!(id, "anthropic" | "google" | "mistral" | "cartesia") {
        return AdapterAvailability::MultiSourceProofAndLegacy;
    }
    match registration_kind(id) {
        RegistrationKind::Custom | RegistrationKind::Generic => AdapterAvailability::LegacyOnly,
        RegistrationKind::None => AdapterAvailability::Unregistered,
    }
}

fn proof_source_descriptors(id: &str) -> Vec<SourceDescriptor> {
    match id {
        "anthropic" => AnthropicDocsAdapter.sources(),
        "google" => GoogleGeminiDocsAdapter.sources(),
        "mistral" => MistralDocsAdapter.sources(),
        "cartesia" => ChangelogFeedAdapter::cartesia().sources(),
        _ => Vec::new(),
    }
}

/// Builds legacy `SourceDescriptor`s for any registered custom or generic provider.
pub fn legacy_descriptors_for_provider(id: &str) -> Option<Vec<SourceDescriptor>> {
    if let Some(descriptors) = custom_spider_source_descriptors(id) {
        return Some(descriptors);
    }

    let (provider, start_url) = SIMPLE_PROVIDERS
        .iter()
        .copied()
        .find(|&(name, _)| name == id)?;
    Some(
        LegacySpiderAdapter::new(DocPageSpider {
            provider,
            start_url,
        })
        .sources(),
    )
}

/// Returns all registered `SourceDescriptor`s for `id`, or `None` if unregistered.
pub fn registered_source_descriptors(id: &str) -> Option<Vec<SourceDescriptor>> {
    let mut descriptors = legacy_descriptors_for_provider(id)?;
    let proof = proof_source_descriptors(id);
    if !proof.is_empty() {
        let mut combined = proof;
        combined.extend(descriptors);
        descriptors = combined;
    }
    Some(descriptors)
}

/// Runs the Scraper v2 multi-source pipeline (`ProviderSourceAdapter` proof adapter when
/// available, wrapped `LegacySpiderAdapter` otherwise) for any registered provider ID.
pub async fn run_registered_provider_v2(
    id: &str,
    limits: CrawlLimits,
    cache: Option<&dyn ConditionalCache>,
) -> Option<Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)>> {
    match id {
        "anthropic" => {
            return Some(run_provider_adapter(&AnthropicDocsAdapter, limits, cache).await);
        }
        "google" => {
            return Some(run_provider_adapter(&GoogleGeminiDocsAdapter, limits, cache).await);
        }
        "mistral" => {
            return Some(run_provider_adapter(&MistralDocsAdapter, limits, cache).await);
        }
        "cartesia" => {
            let adapter = ChangelogFeedAdapter::cartesia();
            return Some(run_provider_adapter(&adapter, limits, cache).await);
        }
        _ => {}
    }

    if let Some(res) = run_custom_spider_v2(id, &limits, cache).await {
        return Some(res);
    }

    let (provider, start_url) = SIMPLE_PROVIDERS
        .iter()
        .copied()
        .find(|&(name, _)| name == id)?;
    let adapter = LegacySpiderAdapter::new(DocPageSpider {
        provider,
        start_url,
    });
    Some(run_provider_adapter(&adapter, limits, cache).await)
}

/// Extracts observations from a fetched `SourceResponse` using the registered
/// legacy spider for `id`, or returns `None` if `id` is unregistered.
pub async fn extract_legacy_registered_source(
    id: &str,
    response: &SourceResponse<'_>,
) -> Option<Result<SourceExtractionOutput>> {
    if let Some(output) = extract_custom_spider_source(id, response).await {
        return Some(output);
    }

    let (provider, start_url) = SIMPLE_PROVIDERS
        .iter()
        .copied()
        .find(|&(name, _)| name == id)?;
    Some(
        LegacySpiderAdapter::new(DocPageSpider {
            provider,
            start_url,
        })
        .extract(response)
        .await,
    )
}

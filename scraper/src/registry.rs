use crate::adapters::feeds::ChangelogFeedAdapter;
use crate::adapters::legacy::LegacySpiderAdapter;
use crate::adapters::structured_docs::{
    AnthropicDocsAdapter, GoogleGeminiDocsAdapter, MistralDocsAdapter,
};
use crate::adapters::structured_json::TypeSafePublicApiAdapter;
use crate::engine::{
    CrawlLimits, RunReceipt, SharedOriginLimiter, run_provider_adapter_with_origins,
    run_spider_receipt,
};
use crate::http_cache::ConditionalCache;
use crate::observation::ModelObservationBundle;
use crate::sources::{
    ProviderMultiSourceReceipt, ProviderSourceAdapter, SourceDescriptor, SourceExtractionOutput,
    SourceResponse,
};
use crate::spiders::{
    adobe::AdobeSpider,
    ai21::Ai21Spider,
    alibaba::AlibabaSpider,
    allenai::AllenAiSpider,
    amazon::AmazonSpider,
    anthropic::AnthropicSpider,
    arcee::ArceeSpider,
    assemblyai::AssemblyAiSpider,
    baai::BaaiSpider,
    baidu::BaiduSpider,
    bfl::BflSpider,
    bytedance::ByteDanceSpider,
    cartesia::CartesiaSpider,
    cloudflare::CloudflareSpider,
    cognition::CognitionSpider,
    cohere::CohereSpider,
    deepgram::{DeepgramPricingAdapter, DeepgramSpider},
    deepseek::DeepSeekSpider,
    doc_page::DocPageSpider,
    elevenlabs::ElevenLabsSpider,
    essentialai::EssentialAiSpider,
    fishaudio::FishAudioSpider,
    google::GoogleSpider,
    heygen::HeyGenSpider,
    hidream::HiDreamSpider,
    huggingface::HuggingFaceSpider,
    hume::{HumeAudioDecisionsAdapter, HumeSpider},
    ibm::IbmSpider,
    ideogram::IdeogramSpider,
    iflytek::IFlyTekSpider,
    inception::{InceptionDocsAdapter, InceptionSpider},
    inclusionai::InclusionAiSpider,
    internlm::InternLmSpider,
    inworld::InworldSpider,
    jina::JinaSpider,
    kakao::KakaoSpider,
    kling::KlingSpider,
    kyutai::KyutaiSpider,
    leonardo::LeonardoSpider,
    lgai::LgAiSpider,
    lightricks::LightricksSpider,
    liquid::LiquidSpider,
    luma::LumaSpider,
    meituan::MeituanSpider,
    meshy::MeshySpider,
    meta::MetaSpider,
    microsoft::MicrosoftSpider,
    minimax::MiniMaxSpider,
    mistral::MistralSpider,
    moonshot::MoonshotSpider,
    naver::NaverSpider,
    nomic::NomicSpider,
    nousresearch::NousResearchSpider,
    nvidia::NvidiaSpider,
    openai::OpenAiSpider,
    openbmb::OpenBmbSpider,
    perplexity::PerplexitySpider,
    pika::PikaSpider,
    poolside::PoolsideSpider,
    primeintellect::PrimeIntellectSpider,
    recraft::{RecraftDocsAdapter, RecraftSpider},
    reka::RekaSpider,
    respan::RespanSpider,
    runway::RunwaySpider,
    sakana::SakanaSpider,
    sarvam::{SarvamDocsAdapter, SarvamSpider},
    sensetime::SenseTimeSpider,
    stabilityai::StabilityAiSpider,
    stepfun::StepFunSpider,
    synthesia::SynthesiaSpider,
    tencent::TencentSpider,
    tii::TiiSpider,
    tripo::TripoSpider,
    typesafe::TypeSafeSpider,
    upstage::UpstageSpider,
    vidu::ViduSpider,
    voyageai::VoyageAiSpider,
    writer::WriterSpider,
    xai::XaiSpider,
    xiaomi::XiaomiSpider,
    yi::YiSpider,
    zai::ZaiSpider,
    zyphra::ZyphraSpider,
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
            shared_origins: Option<SharedOriginLimiter>,
        ) -> Option<Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)>> {
            match id {
                $(
                    $id => Some(
                        run_provider_adapter_with_origins(
                            &LegacySpiderAdapter::new($spider),
                            limits.clone(),
                            cache,
                            shared_origins,
                        )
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
    // Baseline core / cloud / retrieval / visual / audio custom spiders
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
    // Promoted from generic to provider-specific custom spiders in Wave 3
    "adobe" => AdobeSpider,
    "ai21" => Ai21Spider,
    "amazon" => AmazonSpider,
    "assemblyai" => AssemblyAiSpider,
    "baidu" => BaiduSpider,
    "bfl" => BflSpider,
    "ibm" => IbmSpider,
    "inworld" => InworldSpider,
    "jina" => JinaSpider,
    "lightricks" => LightricksSpider,
    "meshy" => MeshySpider,
    "minimax" => MiniMaxSpider,
    "naver" => NaverSpider,
    "nomic" => NomicSpider,
    "nvidia" => NvidiaSpider,
    "recraft" => RecraftSpider,
    "reka" => RekaSpider,
    "runway" => RunwaySpider,
    "stabilityai" => StabilityAiSpider,
    "stepfun" => StepFunSpider,
    "tencent" => TencentSpider,
    "tripo" => TripoSpider,
    "upstage" => UpstageSpider,
    "vidu" => ViduSpider,
    "writer" => WriterSpider,
    // Previously unregistered baseline providers promoted with custom spiders
    "hidream" => HiDreamSpider,
    "pika" => PikaSpider,
    // Wave 3 Decision API creators
    "typesafe" => TypeSafeSpider,
    "cloudflare" => CloudflareSpider,
    "liquid" => LiquidSpider,
    "respan" => RespanSpider,
    // Wave 3 verified first-party open-weight / multimodal creators (Hugging Face JSON API)
    "allenai" => AllenAiSpider,
    "arcee" => ArceeSpider,
    "baai" => BaaiSpider,
    "essentialai" => EssentialAiSpider,
    "fishaudio" => FishAudioSpider,
    "huggingface" => HuggingFaceSpider,
    "inclusionai" => InclusionAiSpider,
    "internlm" => InternLmSpider,
    "kakao" => KakaoSpider,
    "kyutai" => KyutaiSpider,
    "lgai" => LgAiSpider,
    "meituan" => MeituanSpider,
    "nousresearch" => NousResearchSpider,
    "openbmb" => OpenBmbSpider,
    "poolside" => PoolsideSpider,
    "primeintellect" => PrimeIntellectSpider,
    "sakana" => SakanaSpider,
    "sarvam" => SarvamSpider,
    "tii" => TiiSpider,
    "zyphra" => ZyphraSpider,
    // Wave 4 custom spiders (missing baseline providers + Yi promotion from generic)
    "cognition" => CognitionSpider,
    "hume" => HumeSpider,
    "iflytek" => IFlyTekSpider,
    "sensetime" => SenseTimeSpider,
    "synthesia" => SynthesiaSpider,
    "yi" => YiSpider,
    // Wave 4.2 custom spiders (Kling llms.txt official Markdown)
    "kling" => KlingSpider,
);

/// Simple providers: scraped with a single public docs URL, no custom logic.
/// All formerly generic providers have either moved to custom spiders (`yi`)
/// or been recorded as unregistered/unsupported (`inflection`, public PAYG API discontinued).
pub const SIMPLE_PROVIDERS: &[(&str, &str)] = &[];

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
    if matches!(
        id,
        "anthropic"
            | "google"
            | "mistral"
            | "cartesia"
            | "typesafe"
            | "hume"
            | "inception"
            | "sarvam"
            | "deepgram"
            | "recraft"
    ) {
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
        "typesafe" => TypeSafePublicApiAdapter::new().sources(),
        "hume" => HumeAudioDecisionsAdapter.sources(),
        "inception" => InceptionDocsAdapter.sources(),
        "sarvam" => SarvamDocsAdapter.sources(),
        "deepgram" => DeepgramPricingAdapter.sources(),
        "recraft" => RecraftDocsAdapter.sources(),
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
    run_registered_provider_v2_with_origins(id, limits, cache, None).await
}

/// Runs the Scraper v2 multi-source pipeline while sharing cross-provider origin cooldowns.
pub async fn run_registered_provider_v2_with_origins(
    id: &str,
    limits: CrawlLimits,
    cache: Option<&dyn ConditionalCache>,
    shared_origins: Option<SharedOriginLimiter>,
) -> Option<Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)>> {
    match id {
        "anthropic" => {
            return Some(
                run_provider_adapter_with_origins(
                    &AnthropicDocsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "google" => {
            return Some(
                run_provider_adapter_with_origins(
                    &GoogleGeminiDocsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "mistral" => {
            return Some(
                run_provider_adapter_with_origins(
                    &MistralDocsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "cartesia" => {
            let adapter = ChangelogFeedAdapter::cartesia();
            return Some(
                run_provider_adapter_with_origins(&adapter, limits, cache, shared_origins).await,
            );
        }
        "typesafe" => {
            let adapter = TypeSafePublicApiAdapter::new();
            return Some(
                run_provider_adapter_with_origins(&adapter, limits, cache, shared_origins).await,
            );
        }
        "hume" => {
            return Some(
                run_provider_adapter_with_origins(
                    &HumeAudioDecisionsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "inception" => {
            return Some(
                run_provider_adapter_with_origins(
                    &InceptionDocsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "sarvam" => {
            return Some(
                run_provider_adapter_with_origins(
                    &SarvamDocsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "deepgram" => {
            return Some(
                run_provider_adapter_with_origins(
                    &DeepgramPricingAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        "recraft" => {
            return Some(
                run_provider_adapter_with_origins(
                    &RecraftDocsAdapter,
                    limits,
                    cache,
                    shared_origins,
                )
                .await,
            );
        }
        _ => {}
    }

    if let Some(res) = run_custom_spider_v2(id, &limits, cache, shared_origins.clone()).await {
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
    Some(run_provider_adapter_with_origins(&adapter, limits, cache, shared_origins).await)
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

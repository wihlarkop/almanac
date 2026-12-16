use crate::engine::{CrawlLimits, RunReceipt, run_spider_receipt};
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

/// Custom-spider provider IDs in sequential execution order.
pub const CUSTOM_PROVIDER_IDS: &[&str] = &[
    "anthropic",
    "google",
    "mistral",
    "openai",
    "cohere",
    "deepseek",
    "xai",
    "alibaba",
    "moonshot",
    "meta",
    "perplexity",
    "elevenlabs",
    "luma",
    "leonardo",
    "voyageai",
    "zai",
    "microsoft",
    "inception",
    "xiaomi",
    "bytedance",
    "cartesia",
    "heygen",
    "ideogram",
    "deepgram",
];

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
    match id {
        "anthropic" => Some(run_spider_receipt(AnthropicSpider, limits).await),
        "google" => Some(run_spider_receipt(GoogleSpider, limits).await),
        "mistral" => Some(run_spider_receipt(MistralSpider, limits).await),
        "openai" => Some(run_spider_receipt(OpenAiSpider, limits).await),
        "cohere" => Some(run_spider_receipt(CohereSpider, limits).await),
        "deepseek" => Some(run_spider_receipt(DeepSeekSpider, limits).await),
        "xai" => Some(run_spider_receipt(XaiSpider, limits).await),
        "alibaba" => Some(run_spider_receipt(AlibabaSpider, limits).await),
        "moonshot" => Some(run_spider_receipt(MoonshotSpider, limits).await),
        "meta" => Some(run_spider_receipt(MetaSpider, limits).await),
        "perplexity" => Some(run_spider_receipt(PerplexitySpider, limits).await),
        "elevenlabs" => Some(run_spider_receipt(ElevenLabsSpider, limits).await),
        "luma" => Some(run_spider_receipt(LumaSpider, limits).await),
        "leonardo" => Some(run_spider_receipt(LeonardoSpider, limits).await),
        "voyageai" => Some(run_spider_receipt(VoyageAiSpider, limits).await),
        "zai" => Some(run_spider_receipt(ZaiSpider, limits).await),
        "microsoft" => Some(run_spider_receipt(MicrosoftSpider, limits).await),
        "inception" => Some(run_spider_receipt(InceptionSpider, limits).await),
        "xiaomi" => Some(run_spider_receipt(XiaomiSpider, limits).await),
        "bytedance" => Some(run_spider_receipt(ByteDanceSpider, limits).await),
        "cartesia" => Some(run_spider_receipt(CartesiaSpider, limits).await),
        "heygen" => Some(run_spider_receipt(HeyGenSpider, limits).await),
        "ideogram" => Some(run_spider_receipt(IdeogramSpider, limits).await),
        "deepgram" => Some(run_spider_receipt(DeepgramSpider, limits).await),
        _ => {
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
    }
}

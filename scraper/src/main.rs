use almanac_scraper::catalog::load_catalog;
use almanac_scraper::diff::{DiffResult, PriceChangeKind, diff};
use almanac_scraper::engine::{CrawlLimits, RunReceipt, RunStatus, run_spider_receipt};
use almanac_scraper::model::ScrapedModel;
use almanac_scraper::spiders::{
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
use clap::Parser;
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

/// Simple providers: scraped with a single public docs URL, no custom logic.
/// Model IDs are extracted from <code> elements via the generic heuristic.
const SIMPLE_PROVIDERS: &[(&str, &str)] = &[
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

#[derive(Parser, Debug)]
#[command(
    name = "scraper",
    about = "Scrape AI provider docs pages and diff against the model catalog"
)]
struct Args {
    /// Provider name to scrape, or "all" to run every provider sequentially.
    /// Examples: anthropic, openai, google, mistral, all
    #[arg(short, long, default_value = "all")]
    provider: String,

    #[arg(short, long, default_value = ".")]
    root: PathBuf,

    /// Write new model YAMLs to models/<provider>/ (does not commit).
    #[arg(short, long)]
    write: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter("warn").init();

    let args = Args::parse();
    if args.write {
        anyhow::bail!(
            "candidate writes are disabled until provider receipts carry authoritative source-coverage evidence"
        );
    }
    validate_provider(&args.provider)?;
    let models_dir = args.root.join("models");

    let catalog = load_catalog(&models_dir)?;
    println!("Loaded {} models from catalog.", catalog.len());

    let cancellation = CancellationToken::new();
    let signal_cancellation = cancellation.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal_cancellation.cancel();
        }
    });
    let receipts = run_all_spiders(&args.provider, cancellation).await?;
    for receipt in &receipts {
        println!(
            "Provider {}: {:?}; {} models; {} fetches",
            receipt.provider,
            receipt.status,
            receipt.models.len(),
            receipt.fetches.len()
        );
    }
    let scraped: Vec<ScrapedModel> = receipts
        .iter()
        .flat_map(|receipt| receipt.models.iter().cloned())
        .collect();
    println!("Discovered {} models from provider pages.", scraped.len());

    let results = diff(&scraped, &catalog);

    let new_count = results
        .iter()
        .filter(|r| matches!(r, DiffResult::New(_)))
        .count();
    let missing_count = results
        .iter()
        .filter(|r| matches!(r, DiffResult::MissingFromDocs { .. }))
        .count();
    let enrich_count = results
        .iter()
        .filter(|r| {
            matches!(
                r,
                DiffResult::PriceChanged {
                    kind: PriceChangeKind::Enrich,
                    ..
                }
            )
        })
        .count();
    let drift_count = results
        .iter()
        .filter(|r| {
            matches!(
                r,
                DiffResult::PriceChanged {
                    kind: PriceChangeKind::DriftAlert,
                    ..
                }
            )
        })
        .count();

    if results.is_empty() {
        if receipts.iter().all(|r| r.status == RunStatus::Complete) {
            println!(
                "\nNo catalog differences were found in completed fetches. Source coverage is unverified; no all-up-to-date claim is made."
            );
        } else {
            println!(
                "\nNo catalog differences were found, but at least one provider run was incomplete; this is not an all-up-to-date result."
            );
        }
        return Ok(());
    }

    println!(
        "Summary: {new_count} new, {enrich_count} stub price fill, {drift_count} official price drift, {missing_count} missing from docs.",
    );

    println!("\n--- Diff Results ---");
    for result in &results {
        match result {
            DiffResult::New(m) => {
                println!(
                    "\n[NEW] {}/{}\n  display: {}\n  context: {:?} | in: {:?} | out: {:?}\n  source: {}",
                    m.provider,
                    m.id,
                    m.display_name.as_deref().unwrap_or("unknown"),
                    m.context_window,
                    m.input_price,
                    m.output_price,
                    m.source_url,
                );
            }
            DiffResult::PriceChanged {
                model: m,
                old_input,
                old_output,
                kind,
            } => {
                // Stub (inferred) entries are safe to enrich; official entries are
                // human-verified, so drift is only flagged for manual review and
                // the catalog file is left untouched.
                let label = match kind {
                    PriceChangeKind::Enrich => "[ENRICH STUB]",
                    PriceChangeKind::DriftAlert => "[DRIFT — verify, not auto-applied]",
                };
                println!(
                    "\n{label} {}/{}\n  input:  {:?} -> {:?}\n  output: {:?} -> {:?}",
                    m.provider, m.id, old_input, m.input_price, old_output, m.output_price,
                );
            }
            DiffResult::MissingFromDocs { provider, id } => {
                println!(
                    "\n[MISSING FROM DOCS] {provider}/{id}  (may be deprecated upstream — review manually)"
                );
            }
            DiffResult::Conflict { id, reason } => {
                println!("\n[CONFLICT] {id}: {reason}");
            }
        }
    }

    Ok(())
}

/// Runs spiders sequentially — one provider at a time, no parallelism.
/// Each provider is isolated: failures are logged but never block the rest.
async fn run_all_spiders(
    provider: &str,
    cancellation: CancellationToken,
) -> Result<Vec<RunReceipt>> {
    let mut all = Vec::new();
    let run_all = provider == "all";

    // ── Custom spiders ────────────────────────────────────────────────────────
    macro_rules! run_custom {
        ($name:expr, $spider:expr) => {
            if run_all || provider == $name {
                println!("  Scraping {}...", $name);
                all.push(
                    run_spider_receipt(
                        $spider,
                        CrawlLimits {
                            cancellation: cancellation.clone(),
                            ..CrawlLimits::default()
                        },
                    )
                    .await?,
                );
            }
        };
    }

    run_custom!("anthropic", AnthropicSpider);
    run_custom!("google", GoogleSpider);
    run_custom!("mistral", MistralSpider);
    run_custom!("openai", OpenAiSpider);
    run_custom!("cohere", CohereSpider);
    run_custom!("deepseek", DeepSeekSpider);
    run_custom!("xai", XaiSpider);
    run_custom!("alibaba", AlibabaSpider);
    run_custom!("moonshot", MoonshotSpider);
    run_custom!("meta", MetaSpider);
    run_custom!("perplexity", PerplexitySpider);
    run_custom!("elevenlabs", ElevenLabsSpider);
    run_custom!("luma", LumaSpider);
    run_custom!("leonardo", LeonardoSpider);
    run_custom!("voyageai", VoyageAiSpider);
    run_custom!("zai", ZaiSpider);
    run_custom!("microsoft", MicrosoftSpider);
    run_custom!("inception", InceptionSpider);
    run_custom!("xiaomi", XiaomiSpider);
    run_custom!("bytedance", ByteDanceSpider);
    run_custom!("cartesia", CartesiaSpider);
    run_custom!("heygen", HeyGenSpider);
    run_custom!("ideogram", IdeogramSpider);
    run_custom!("deepgram", DeepgramSpider);

    // ── Simple providers (DocPageSpider) ──────────────────────────────────────
    for &(name, url) in SIMPLE_PROVIDERS {
        if run_all || provider == name {
            println!("  Scraping {name}...");
            all.push(
                run_spider_receipt(
                    DocPageSpider {
                        provider: name,
                        start_url: url,
                    },
                    CrawlLimits {
                        cancellation: cancellation.clone(),
                        ..CrawlLimits::default()
                    },
                )
                .await?,
            );
        }
    }
    Ok(all)
}

fn validate_provider(provider: &str) -> Result<()> {
    if provider == "all" {
        return Ok(());
    }
    // Keep CLI eligibility aligned with the machine-readable registry. The CI
    // parity checker separately verifies these eligible ids have dispatches.
    let registry: serde_json::Value = serde_json::from_str(include_str!("../providers.json"))?;
    let providers = registry["providers"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("scraper provider registry is malformed"))?;
    let mut known: Vec<&str> = providers
        .iter()
        .filter(|entry| entry["registration"] == "custom" || entry["registration"] == "generic")
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    if known.contains(&provider) {
        return Ok(());
    }
    known.sort_unstable();
    anyhow::bail!(
        "unknown provider '{provider}'. Use 'all' or one of: {}",
        known.join(", ")
    )
}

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
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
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

    /// Write a machine-readable run receipt to this path.
    #[arg(long)]
    report_json: Option<PathBuf>,
}

#[derive(Serialize)]
struct ProviderReport {
    id: String,
    registration: String,
    disposition: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    receipt: Option<RunReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_message: Option<String>,
    source_coverage: &'static str,
}

#[derive(Serialize)]
struct Report {
    schema_version: u8,
    source_coverage: &'static str,
    providers: Vec<ProviderReport>,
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
    let registry: serde_json::Value = serde_json::from_str(include_str!("../providers.json"))?;
    let registry_providers = registry["providers"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("scraper provider registry is malformed"))?;
    let (receipts, failures) = run_all_spiders(&args.provider, cancellation.clone()).await?;
    let scraped: Vec<ScrapedModel> = receipts
        .iter()
        .flat_map(|r| r.models.iter().cloned())
        .collect();
    let report = build_provider_reports(
        registry_providers,
        receipts,
        failures,
        &args.provider,
        cancellation.is_cancelled(),
    );
    for entry in &report {
        if let Some(r) = &entry.receipt {
            println!(
                "Provider {}: {}; {} models; {} fetches",
                entry.id,
                entry.disposition,
                r.models.len(),
                r.fetches.len()
            );
        } else {
            println!("Provider {}: {}", entry.id, entry.disposition);
        }
    }
    if let Some(path) = args.report_json {
        let json = serde_json::to_string_pretty(&Report {
            schema_version: 1,
            source_coverage: "unverified",
            providers: report,
        })?;
        fs::write(path, format!("{json}\n"))?;
    }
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
        println!(
            "\nNo catalog differences were found. Source coverage remains unverified; this run makes no up-to-date conclusion."
        );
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
            DiffResult::UnverifiedPrice { id, reason } => {
                println!("[UNVERIFIED PRICE] {id}: {reason}");
            }
        }
    }

    Ok(())
}

fn build_provider_reports(
    registry_providers: &[serde_json::Value],
    receipts: Vec<RunReceipt>,
    mut failures: HashMap<String, String>,
    selected_provider: &str,
    cancelled: bool,
) -> Vec<ProviderReport> {
    let mut by_provider: HashMap<String, RunReceipt> = receipts
        .into_iter()
        .map(|receipt| (receipt.provider.clone(), receipt))
        .collect();
    registry_providers
        .iter()
        .filter_map(|entry| {
            let id = entry["id"].as_str()?;
            if selected_provider != "all" && selected_provider != id {
                return None;
            }
            let registration = entry["registration"].as_str().unwrap_or("unknown");
            let receipt = by_provider.remove(id);
            let registered = registration == "custom" || registration == "generic";
            let disposition = match receipt.as_ref() {
                Some(r)
                    if r.fetches
                        .iter()
                        .any(|f| f.outcome == almanac_scraper::engine::FetchOutcome::Cancelled) =>
                {
                    "cancelled"
                }
                Some(r) => match r.status {
                    RunStatus::Complete => "complete",
                    RunStatus::Partial => "partial",
                    RunStatus::Failed => "failed",
                    RunStatus::Blocked => "blocked",
                    RunStatus::NoDiscovery => "no_discovery",
                },
                None if cancelled && registered => "cancelled",
                None if registered => "not_run",
                None => "unregistered",
            };
            Some(ProviderReport {
                id: id.to_string(),
                registration: registration.to_string(),
                disposition: disposition.to_string(),
                receipt,
                failure_message: failures.remove(id),
                source_coverage: "unverified",
            })
        })
        .collect()
}

/// Runs spiders sequentially — one provider at a time, no parallelism.
/// Each provider is isolated: failures are logged but never block the rest.
async fn run_all_spiders(
    provider: &str,
    cancellation: CancellationToken,
) -> Result<(Vec<RunReceipt>, HashMap<String, String>)> {
    let mut all = Vec::new();
    let mut failures = HashMap::new();
    let run_all = provider == "all";

    // ── Custom spiders ────────────────────────────────────────────────────────
    macro_rules! run_custom {
        ($name:expr, $spider:expr) => {
            if (run_all || provider == $name) && !cancellation.is_cancelled() {
                println!("  Scraping {}...", $name);
                let result = run_spider_receipt(
                    $spider,
                    CrawlLimits {
                        cancellation: cancellation.clone(),
                        ..CrawlLimits::default()
                    },
                )
                .await;
                all.push(match result {
                    Ok(receipt) => receipt,
                    Err(error) => {
                        failures.insert($name.to_string(), error.to_string());
                        failed_receipt($name)
                    }
                });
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
        if (run_all || provider == name) && !cancellation.is_cancelled() {
            println!("  Scraping {name}...");
            let result = run_spider_receipt(
                DocPageSpider {
                    provider: name,
                    start_url: url,
                },
                CrawlLimits {
                    cancellation: cancellation.clone(),
                    ..CrawlLimits::default()
                },
            )
            .await;
            all.push(match result {
                Ok(receipt) => receipt,
                Err(error) => {
                    failures.insert(name.to_string(), error.to_string());
                    failed_receipt(name)
                }
            });
        }
    }
    Ok((all, failures))
}

fn failed_receipt(provider: &str) -> RunReceipt {
    RunReceipt {
        provider: provider.to_string(),
        status: RunStatus::Failed,
        models: Vec::new(),
        fetches: Vec::new(),
        discovered: 0,
    }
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
    let mut all_ids: Vec<&str> = providers
        .iter()
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    let mut known: Vec<&str> = providers
        .iter()
        .filter(|entry| entry["registration"] == "custom" || entry["registration"] == "generic")
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    if all_ids.contains(&provider) && !known.contains(&provider) {
        return Ok(());
    }
    if known.contains(&provider) {
        return Ok(());
    }
    all_ids.sort_unstable();
    known.sort_unstable();
    anyhow::bail!(
        "unknown provider '{provider}'. Use 'all' or one of: {}",
        known.join(", ")
    )
}

#[cfg(test)]
mod report_tests {
    use super::*;
    use almanac_scraper::engine::{FetchOutcome, FetchReceipt};

    fn receipt(provider: &str, status: RunStatus) -> RunReceipt {
        RunReceipt {
            provider: provider.to_string(),
            status,
            models: Vec::new(),
            fetches: Vec::new(),
            discovered: 0,
        }
    }

    #[test]
    fn all_report_accounts_for_each_registry_provider_and_maps_statuses() {
        let registry = vec![
            serde_json::json!({"id":"complete","registration":"generic"}),
            serde_json::json!({"id":"partial","registration":"custom"}),
            serde_json::json!({"id":"failed","registration":"custom"}),
            serde_json::json!({"id":"blocked","registration":"generic"}),
            serde_json::json!({"id":"empty","registration":"generic"}),
            serde_json::json!({"id":"cancelled","registration":"custom"}),
            serde_json::json!({"id":"pending","registration":"generic"}),
            serde_json::json!({"id":"missing-adapter","registration":"none"}),
        ];
        let cancelled = RunReceipt {
            fetches: vec![FetchReceipt {
                requested_url: "https://example.invalid".into(),
                final_url: None,
                status_code: None,
                attempts: 0,
                bytes: 0,
                outcome: FetchOutcome::Cancelled,
                retry_after_seconds: None,
                message: Some("cancelled before fetch".into()),
            }],
            ..receipt("cancelled", RunStatus::Blocked)
        };
        let reports = build_provider_reports(
            &registry,
            vec![
                receipt("complete", RunStatus::Complete),
                receipt("partial", RunStatus::Partial),
                receipt("failed", RunStatus::Failed),
                receipt("blocked", RunStatus::Blocked),
                receipt("empty", RunStatus::NoDiscovery),
                cancelled,
            ],
            HashMap::from([("failed".to_string(), "synthetic failure".to_string())]),
            "all",
            false,
        );
        let dispositions: Vec<_> = reports
            .iter()
            .map(|report| (report.id.as_str(), report.disposition.as_str()))
            .collect();
        assert_eq!(reports.len(), registry.len());
        assert_eq!(
            dispositions,
            [
                ("complete", "complete"),
                ("partial", "partial"),
                ("failed", "failed"),
                ("blocked", "blocked"),
                ("empty", "no_discovery"),
                ("cancelled", "cancelled"),
                ("pending", "not_run"),
                ("missing-adapter", "unregistered"),
            ]
        );
        assert_eq!(
            reports[2].failure_message.as_deref(),
            Some("synthetic failure")
        );
        assert!(
            reports
                .iter()
                .all(|report| report.source_coverage == "unverified")
        );
    }

    #[test]
    fn cancelled_remaining_registered_providers_are_marked_cancelled() {
        let registry = vec![serde_json::json!({"id":"pending","registration":"generic"})];
        let reports = build_provider_reports(&registry, Vec::new(), HashMap::new(), "all", true);
        assert_eq!(reports[0].disposition, "cancelled");
    }
}

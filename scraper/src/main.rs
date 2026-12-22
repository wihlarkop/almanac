use almanac_scraper::catalog::{CatalogSnapshot, load_catalog_snapshot};
use almanac_scraper::engine::{
    CrawlLimits, FetchOutcome, RunReceipt, RunStatus, SharedOriginLimiter,
};
use almanac_scraper::http_cache::{BoundedDiskConditionalCache, ConditionalCache};
use almanac_scraper::manifest::{
    BaseIdentity, CANDIDATE_MANIFEST_FILENAME, CandidateManifest, CandidateManifestEntry,
    CandidateOperationType, capture_base_identity,
};
use almanac_scraper::observation::{
    FieldState, ModelObservationBundle, ObservedField, ObservedLifecycle,
    PricingDimensionObservation,
};
use almanac_scraper::reconcile::{DriftKind, ReconciliationResult, reconcile_observations};
use almanac_scraper::registry::{
    CUSTOM_PROVIDER_IDS, SIMPLE_PROVIDERS, adapter_availability,
    run_registered_provider_v2_with_origins,
};
use almanac_scraper::review_queue::ReviewQueueReport;
use almanac_scraper::sources::{
    ProviderMultiSourceReceipt, SourceCoverageClaim, SourceKind, SourceOutcome, SourceRunReceipt,
};
use almanac_scraper::staging_fs::{
    StagingRoot, reject_symlinks_and_reparse_points, write_atomic_replace,
};
use almanac_scraper::staging_orchestrator::{
    CandidateTreeValidationInput, CandidateValidationOutcome, PublicationReadinessDecision,
    RunOutcomeKind, StagedCandidateInput, discard_staging_run, inspect_staging_parent,
    validate_staged_candidate_tree, validate_staged_manifest,
};
use almanac_scraper::writer::stage_candidate_bundle;
use anyhow::{Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

#[derive(Parser, Debug)]
#[command(
    name = "scraper",
    about = "Scrape AI provider docs pages and reconcile against the model catalog"
)]
struct Args {
    /// Provider name to scrape, or "all" to run every registered provider with bounded concurrency.
    /// Examples: anthropic, openai, google, mistral, all
    #[arg(short, long, default_value = "all")]
    provider: String,

    #[arg(short, long, default_value = ".")]
    root: PathBuf,

    /// Disabled direct-write flag (kept to fail closed; use --stage-dir instead).
    #[arg(short, long)]
    write: bool,

    /// Write a machine-readable run receipt to this path.
    #[arg(long)]
    report_json: Option<PathBuf>,

    /// Enable isolated review-only candidate staging under <PATH>/run-<run_id>.
    #[arg(long)]
    stage_dir: Option<PathBuf>,

    /// Optional bounded on-disk HTTP conditional cache directory.
    #[arg(long)]
    cache_dir: Option<PathBuf>,

    /// Write deterministic ReviewQueueReport JSON to this path.
    #[arg(long)]
    review_json: Option<PathBuf>,

    /// Write human-readable ReviewQueueReport Markdown summary to this path.
    #[arg(long)]
    review_summary: Option<PathBuf>,

    /// Offline inspection of run directories under a staging parent directory.
    #[arg(long)]
    inspect_staging: Option<PathBuf>,

    /// Offline re-validation of an existing isolated run-<run_id> staging directory.
    #[arg(long)]
    validate_staging: Option<PathBuf>,

    /// Safely remove an isolated staging run directory after verification.
    #[arg(long)]
    discard_staging: Option<PathBuf>,

    /// Optional explicit run identifier (default: UTC timestamp + process ID).
    #[arg(long)]
    run_id: Option<String>,

    /// Maximum number of providers scraped concurrently (1..=16).
    #[arg(long, default_value_t = 6)]
    concurrency: usize,
}

#[derive(Serialize)]
struct ProviderReport {
    id: String,
    registration: String,
    disposition: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    receipt: Option<RunReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_message: Option<String>,
    source_coverage: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    multi_source_receipt: Option<ProviderMultiSourceReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    adapter_availability: Option<&'static str>,
}

#[derive(Serialize)]
struct Report {
    schema_version: u8,
    source_coverage: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    generated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_duration_ms: Option<u64>,
    providers: Vec<ProviderReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_status: Option<RunOutcomeKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    readiness: Option<PublicationReadinessDecision>,
    /// Review queue entry counts, so a `partial` run still shows whether it found candidates.
    review_counts_by_category: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    staging_run_dir: Option<String>,
    /// Staged candidate files relative to `staging_run_dir` (`models/<provider>/<id>.yaml`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    staged_candidates: Vec<String>,
}

#[derive(Deserialize)]
struct StoredReportReceipts {
    #[serde(default)]
    run_id: Option<String>,
    #[serde(default)]
    run_status: Option<RunOutcomeKind>,
    #[serde(default)]
    staged_candidates: Vec<String>,
    providers: Vec<StoredProviderReceipt>,
}

#[derive(Deserialize)]
struct StoredProviderReceipt {
    #[serde(default)]
    multi_source_receipt: Option<ProviderMultiSourceReceipt>,
}

#[derive(Serialize)]
struct ValidateStagingOutput {
    reconciliation: almanac_scraper::manifest::BaseReconciliationReport,
    outcome: CandidateValidationOutcome,
}

struct StagingOutcomeSummary {
    run_dir: PathBuf,
    isolated_dir_created: bool,
    staged_candidates: Vec<String>,
    /// Final cancellation sample. Everything reported after staging uses this value.
    cancelled: bool,
    run_status: RunOutcomeKind,
    readiness: PublicationReadinessDecision,
}

/// Recorded in the manifest failure reasons and readiness reasons of an interrupted staging run.
const CANCELLED_REASON: &str = "run was cancelled before it finished";

/// Report folders below the staging parent. Only the first is written, the second is a legacy
/// location that is still read.
const REPORT_FOLDERS: [&str; 2] = [".reports", "reports"];

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().with_env_filter("warn").init();

    let args = Args::parse();
    if args.write {
        eprintln!(
            "Error: candidate writes are disabled until provider receipts carry authoritative source-coverage evidence; use --stage-dir for isolated review-only staging"
        );
        return ExitCode::from(2);
    }

    let offline_count = usize::from(args.inspect_staging.is_some())
        + usize::from(args.validate_staging.is_some())
        + usize::from(args.discard_staging.is_some());
    if offline_count > 1 {
        eprintln!(
            "Error: --inspect-staging, --validate-staging, and --discard-staging are mutually exclusive"
        );
        return ExitCode::from(2);
    }
    if offline_count > 0 && (args.stage_dir.is_some() || args.cache_dir.is_some()) {
        eprintln!(
            "Error: offline staging commands cannot be combined with --stage-dir or --cache-dir"
        );
        return ExitCode::from(2);
    }

    if let Some(ref stage_parent) = args.inspect_staging {
        return run_inspect_staging(stage_parent, &args.root);
    }
    if let Some(ref run_dir) = args.validate_staging {
        return run_validate_staging(run_dir, &args.root);
    }
    if let Some(ref run_dir) = args.discard_staging {
        return run_discard_staging(run_dir, &args.root);
    }

    if let Err(err) = validate_provider(&args.provider) {
        eprintln!("Error: {err:#}");
        return ExitCode::from(2);
    }

    if let Some(ref explicit_run_id) = args.run_id
        && let Err(err) = validate_run_id_arg(explicit_run_id)
    {
        eprintln!("Error: {err:#}");
        return ExitCode::from(2);
    }

    let generated_at = utc_now_rfc3339();
    let run_id = match args.run_id.as_deref() {
        Some(id) => id.to_string(),
        None => default_run_id(&generated_at),
    };
    // Checked before any request is made. `reserve_report_dir` enforces it during staging.
    if let Some(ref stage_dir) = args.stage_dir
        && let Err(err) = ensure_run_id_has_no_reports(stage_dir, &run_id)
    {
        eprintln!("Error: {err:#}");
        return ExitCode::from(2);
    }

    let catalog_snapshot = match load_catalog_snapshot(&args.root) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            eprintln!("Error loading catalog snapshot: {err:#}");
            return ExitCode::from(4);
        }
    };
    println!(
        "Loaded {} models from catalog.",
        catalog_snapshot.models.len()
    );

    let cache: Option<Arc<dyn ConditionalCache>> = match &args.cache_dir {
        Some(path) => match BoundedDiskConditionalCache::with_defaults(path) {
            Ok(cache) => Some(Arc::new(cache)),
            Err(err) => {
                eprintln!("Error initializing conditional cache: {err:#}");
                return ExitCode::from(2);
            }
        },
        None => None,
    };

    let registry: serde_json::Value = match serde_json::from_str(include_str!("../providers.json"))
    {
        Ok(val) => val,
        Err(err) => {
            eprintln!("Error loading scraper provider registry: {err:#}");
            return ExitCode::from(2);
        }
    };
    let Some(registry_providers) = registry["providers"].as_array() else {
        eprintln!("Error: scraper provider registry is malformed");
        return ExitCode::from(2);
    };

    let effective_scope: Vec<String> = registry_providers
        .iter()
        .filter_map(|entry| entry["id"].as_str())
        .filter(|id| args.provider == "all" || args.provider == *id)
        .map(ToString::to_string)
        .collect();

    let base_identity = match capture_base_identity(
        &args.root,
        &args.provider,
        effective_scope.clone(),
        &run_id,
        1,
    ) {
        Ok(base) => base,
        Err(err) => {
            eprintln!("Error capturing catalog base identity: {err:#}");
            return ExitCode::from(4);
        }
    };
    let base_identity_label = format!("catalog-sha256:{}", base_identity.snapshot_digest.sha256);

    let cancellation = CancellationToken::new();
    let signal_cancellation = cancellation.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal_cancellation.cancel();
        }
    });

    let run_began = tokio::time::Instant::now();
    let concurrency = args.concurrency.clamp(1, 16);
    let (multi_receipts, all_bundles, failures, provider_durations, dispatched_count) =
        match run_all_providers_v2(
            &args.provider,
            cancellation.clone(),
            cache,
            &generated_at,
            concurrency,
        )
        .await
        {
            Ok(res) => res,
            Err(err) => {
                eprintln!("Error running provider adapters: {err:#}");
                return ExitCode::from(3);
            }
        };
    let total_duration_ms = run_began.elapsed().as_millis() as u64;

    let all_source_receipts: Vec<SourceRunReceipt> = multi_receipts
        .iter()
        .flat_map(|r| r.sources.iter().cloned())
        .collect();

    let has_discovery_failure = cancellation.is_cancelled()
        || !failures.is_empty()
        || (dispatched_count > 0
            && multi_receipts.iter().any(|msr| {
                is_discovery_failure_outcome(msr.overall_outcome)
                    || msr.sources.iter().any(|s| {
                        s.fetches
                            .iter()
                            .any(|f| f.outcome == FetchOutcome::Cancelled)
                    })
            }));

    let mut provider_reports = build_provider_reports_v2(
        registry_providers,
        multi_receipts,
        failures,
        &args.provider,
        cancellation.is_cancelled(),
    );
    for entry in &mut provider_reports {
        entry.duration_ms = provider_durations.get(&entry.id).copied();
    }

    for entry in &provider_reports {
        let dur_suffix = entry
            .duration_ms
            .map(|ms| format!(" ({ms}ms)"))
            .unwrap_or_default();
        if let Some(msr) = &entry.multi_source_receipt {
            let fetch_count: usize = msr.sources.iter().map(|s| s.fetches.len()).sum();
            println!(
                "Provider {}: {}; {} observations; {} fetches across {} source(s){dur_suffix}",
                entry.id,
                entry.disposition,
                msr.observations_count,
                fetch_count,
                msr.sources.len()
            );
        } else if let Some(r) = &entry.receipt {
            println!(
                "Provider {}: {}; {} models; {} fetches{dur_suffix}",
                entry.id,
                entry.disposition,
                r.models.len(),
                r.fetches.len()
            );
        } else {
            println!("Provider {}: {}{dur_suffix}", entry.id, entry.disposition);
        }
    }
    print_provider_disposition_summary(&provider_reports, total_duration_ms);
    println!(
        "Discovered {} observation bundle(s) from provider sources.",
        all_bundles.len()
    );

    let reconciliation =
        reconcile_observations(&all_bundles, &all_source_receipts, &catalog_snapshot);
    let review_report = ReviewQueueReport::from_reconciliation(
        &run_id,
        &generated_at,
        Some(base_identity_label),
        &reconciliation,
        &all_source_receipts,
    );

    print_reconciliation_summary(&reconciliation, &review_report);

    let staging_summary = if let Some(ref stage_dir) = args.stage_dir {
        Some(run_staging_stage(
            stage_dir,
            &args.root,
            &run_id,
            &base_identity,
            &effective_scope,
            &catalog_snapshot,
            &reconciliation,
            &all_bundles,
            &all_source_receipts,
            &review_report,
            has_discovery_failure,
            &cancellation,
        ))
    } else {
        None
    };

    // A staging run already took its last cancellation sample; a dry run takes it here. Status,
    // reports and exit code below all use this one value, so a later signal cannot split them.
    let cancelled = match &staging_summary {
        Some(staged) => staged.cancelled,
        None => run_was_cancelled(cancellation.is_cancelled(), &all_source_receipts),
    };
    let (run_status, readiness, staging_run_dir) = match &staging_summary {
        Some(staged) => {
            if staged.isolated_dir_created {
                println!(
                    "Staged {} candidate(s) in {} (status: {}, readiness: {:?}).",
                    staged.staged_candidates.len(),
                    staged.run_dir.display(),
                    staged.run_status,
                    staged.readiness
                );
            }
            if staged.readiness == PublicationReadinessDecision::ReadyForHumanReview {
                println!(
                    "After human review, copy accepted files from {} into models/ on a normal branch (see docs/operations/manual-scraper.md).",
                    staged.run_dir.join("models").display()
                );
            }
            (
                staged.run_status,
                Some(staged.readiness.clone()),
                staged
                    .isolated_dir_created
                    .then(|| staged.run_dir.display().to_string()),
            )
        }
        None => (
            classify_dry_run_status(
                cancelled,
                dispatched_count,
                &all_source_receipts,
                &reconciliation,
            ),
            None,
            None,
        ),
    };

    println!("Run status: {run_status}.");
    let staged_candidates = staging_summary
        .as_ref()
        .map(|staged| staged.staged_candidates.clone())
        .unwrap_or_default();

    let report_payload = Report {
        schema_version: 1,
        source_coverage: "unverified",
        generated_at: Some(generated_at.clone()),
        total_duration_ms: Some(total_duration_ms),
        providers: provider_reports,
        run_id: Some(run_id.clone()),
        run_status: Some(run_status),
        readiness,
        review_counts_by_category: review_report.counts_by_category.clone(),
        staging_run_dir,
        staged_candidates,
    };

    let mut report_write_error = false;
    let report_json_str = match serde_json::to_string_pretty(&report_payload) {
        Ok(json) => format!("{json}\n"),
        Err(err) => {
            eprintln!("Error serializing scraper report: {err:#}");
            report_write_error = true;
            String::new()
        }
    };
    let review_json_str = match review_report.to_pretty_json() {
        Ok(json) => format!("{json}\n"),
        Err(err) => {
            eprintln!("Error serializing review queue report: {err:#}");
            report_write_error = true;
            String::new()
        }
    };
    let review_summary_str = review_report.render_human_summary();

    if let Some(ref path) = args.report_json
        && !report_json_str.is_empty()
        && let Err(err) = write_output_file(path, report_json_str.as_bytes())
    {
        eprintln!("Error writing --report-json: {err:#}");
        report_write_error = true;
    }
    if let Some(ref path) = args.review_json
        && !review_json_str.is_empty()
        && let Err(err) = write_output_file(path, review_json_str.as_bytes())
    {
        eprintln!("Error writing --review-json: {err:#}");
        report_write_error = true;
    }
    if let Some(ref path) = args.review_summary
        && let Err(err) = write_output_file(path, review_summary_str.as_bytes())
    {
        eprintln!("Error writing --review-summary: {err:#}");
        report_write_error = true;
    }

    if let Some(ref stage_dir) = args.stage_dir
        && staging_summary
            .as_ref()
            .is_some_and(|staged| staged.isolated_dir_created)
        && !report_json_str.is_empty()
        && !review_json_str.is_empty()
    {
        match write_staged_reports(
            stage_dir,
            &args.root,
            &run_id,
            &report_json_str,
            &review_json_str,
            &review_summary_str,
        ) {
            Ok(dir) => println!("Auxiliary reports written to {}.", dir.display()),
            Err(err) => {
                eprintln!("Error writing staged auxiliary reports: {err:#}");
                report_write_error = true;
            }
        }
    }

    if cancelled || has_discovery_failure {
        return ExitCode::from(3);
    }

    if let Some(staged) = staging_summary
        && let PublicationReadinessDecision::NotEligible { reasons } = staged.readiness
    {
        eprintln!("Error during staging/validation: {}", reasons.join("; "));
        return ExitCode::from(4);
    }

    if report_write_error {
        return ExitCode::from(4);
    }

    ExitCode::SUCCESS
}

fn run_inspect_staging(stage_parent: &Path, catalog_root: &Path) -> ExitCode {
    match inspect_staging_parent(stage_parent, catalog_root) {
        Ok(inspections) => match serde_json::to_string_pretty(&inspections) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Error serializing staging inspection output: {err:#}");
                ExitCode::from(4)
            }
        },
        Err(err) => {
            eprintln!("Error inspecting staging parent: {err:#}");
            ExitCode::from(4)
        }
    }
}

fn run_validate_staging(run_dir: &Path, catalog_root: &Path) -> ExitCode {
    let staging_root = match StagingRoot::open_existing_run(run_dir, catalog_root) {
        Ok(root) => root,
        Err(err) => {
            eprintln!("Error opening staging run: {err:#}");
            return ExitCode::from(4);
        }
    };
    let manifest_path = staging_root.root().join(CANDIDATE_MANIFEST_FILENAME);
    let manifest =
        match CandidateManifest::load_and_verify_against_staging(&manifest_path, &staging_root) {
            Ok(m) => m,
            Err(err) => {
                eprintln!("Error verifying candidate manifest: {err:#}");
                return ExitCode::from(4);
            }
        };

    let source_receipts = match load_sibling_source_receipts(&staging_root, &manifest) {
        Ok(receipts) => receipts,
        Err(err) => {
            eprintln!("Error loading sibling source receipts: {err:#}");
            return ExitCode::from(4);
        }
    };

    let (reconciliation, outcome) =
        match validate_staged_manifest(&manifest, &staging_root, catalog_root, &source_receipts) {
            Ok(res) => res,
            Err(err) => {
                eprintln!("Error validating staged manifest: {err:#}");
                return ExitCode::from(4);
            }
        };

    let output = ValidateStagingOutput {
        reconciliation,
        outcome,
    };
    match serde_json::to_string_pretty(&output) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("Error serializing validation result: {err:#}");
            return ExitCode::from(4);
        }
    }

    let eligible = output.reconciliation.publication_eligible
        && !output.reconciliation.stale_base
        && output.reconciliation.collisions.is_empty()
        && matches!(
            output.outcome.readiness,
            PublicationReadinessDecision::ReadyForHumanReview
                | PublicationReadinessDecision::NoChanges
        );

    if eligible {
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "Error: staged run failed validation/reconciliation: {:?}",
            output.outcome.blocking_reasons
        );
        ExitCode::from(4)
    }
}

fn run_discard_staging(run_dir: &Path, catalog_root: &Path) -> ExitCode {
    match discard_staging_run(run_dir, catalog_root) {
        Ok(()) => {
            println!("Discarded isolated staging run {}", run_dir.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Error discarding staging run: {err:#}");
            ExitCode::from(4)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_staging_stage(
    stage_dir: &Path,
    catalog_root: &Path,
    run_id: &str,
    base_identity: &BaseIdentity,
    effective_scope: &[String],
    catalog_snapshot: &CatalogSnapshot,
    reconciliation: &ReconciliationResult,
    all_bundles: &[ModelObservationBundle],
    all_source_receipts: &[SourceRunReceipt],
    review_report: &ReviewQueueReport,
    has_discovery_failure: bool,
    cancellation: &CancellationToken,
) -> StagingOutcomeSummary {
    // Staging blocks this thread, but the Ctrl+C task runs on a runtime worker thread, so the
    // token can still change at any point below. Once cancelled it stays cancelled.
    let is_cancelled = || run_was_cancelled(cancellation.is_cancelled(), all_source_receipts);
    let failed_before_staging = |run_dir: PathBuf, isolated_dir_created: bool, message: String| {
        let cancelled = is_cancelled();
        let mut reasons = vec![message];
        if cancelled {
            reasons.insert(0, CANCELLED_REASON.to_string());
        }
        StagingOutcomeSummary {
            run_dir,
            isolated_dir_created,
            staged_candidates: Vec::new(),
            cancelled,
            run_status: if cancelled {
                RunOutcomeKind::Cancelled
            } else {
                RunOutcomeKind::Failed
            },
            readiness: PublicationReadinessDecision::NotEligible { reasons },
        }
    };

    let mut staging_root = match StagingRoot::create_isolated(stage_dir, catalog_root, run_id) {
        Ok(root) => root,
        Err(err) => {
            return failed_before_staging(
                stage_dir.join(format!("run-{run_id}")),
                false,
                format!("failed to create isolated staging root: {err:#}"),
            );
        }
    };
    let run_dir = staging_root.root().to_path_buf();
    // Must come before any manifest is written, so that a report found next to a manifest can only
    // have been written by the same run, even if this process is killed.
    if let Err(err) = reserve_report_dir(stage_dir, run_id) {
        return failed_before_staging(
            run_dir,
            false,
            format!("failed to reserve the report directory: {err:#}"),
        );
    }
    let models_dir = catalog_root.join("models");

    let mut manifest =
        CandidateManifest::new_incomplete(run_id, base_identity.clone(), effective_scope.to_vec());
    if let Err(err) = manifest.write_incomplete(&staging_root) {
        return failed_before_staging(
            run_dir,
            true,
            format!("failed to write incomplete manifest: {err:#}"),
        );
    }

    if all_source_receipts.is_empty() {
        let reason = "no source run receipts recorded".to_string();
        if !manifest.failure_reasons.contains(&reason) {
            manifest.failure_reasons.push(reason);
        }
    }

    if has_discovery_failure {
        for receipt in all_source_receipts {
            if !matches!(
                receipt.outcome,
                SourceOutcome::Complete | SourceOutcome::NoDiscovery
            ) {
                let detail = receipt
                    .error
                    .as_deref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default();
                let reason = format!(
                    "source '{}' ({}) ended with outcome '{}'{}",
                    receipt.source_id, receipt.provider_id, receipt.outcome, detail
                );
                if !manifest.failure_reasons.contains(&reason) {
                    manifest.failure_reasons.push(reason);
                }
            }
        }
    }

    // Drafts found by an already cancelled discovery are still written for inspection. A signal that
    // arrives while they are being written stops the loop.
    let cancelled_before_staging = is_cancelled();
    for candidate in &reconciliation.candidates {
        if !cancelled_before_staging && is_cancelled() {
            break;
        }
        if candidate.catalog_exists || !candidate.conflicts.is_empty() {
            continue;
        }
        if !catalog_snapshot.providers.contains(&candidate.provider) {
            continue;
        }
        let matching_bundles: Vec<&ModelObservationBundle> = all_bundles
            .iter()
            .filter(|b| b.provider == candidate.provider && b.model_id == candidate.model_id)
            .collect();
        let Some(merged_bundle) =
            merge_bundles_for_staging(&matching_bundles, candidate.lifecycle_status)
        else {
            continue;
        };

        match stage_candidate_bundle(&mut staging_root, &merged_bundle, &models_dir) {
            Ok(staged) => {
                let rel_path = forward_slash_path(&staged.relative_path);
                let review_entry_ids: Vec<String> = review_report
                    .entries
                    .iter()
                    .filter(|e| e.provider == staged.provider && e.model_id == staged.model_id)
                    .map(|e| e.entry_id.clone())
                    .collect();
                let source_refs: BTreeSet<String> = matching_bundles
                    .iter()
                    .map(|b| format!("{}:{}", b.source_id, b.source_url))
                    .collect();
                manifest.candidates.push(CandidateManifestEntry {
                    relative_path: rel_path,
                    provider: staged.provider,
                    model_id: staged.model_id,
                    sha256: staged.sha256,
                    byte_len: staged.byte_len,
                    operation_type: CandidateOperationType::CreateNewModel,
                    review_entry_ids,
                    source_receipt_refs: source_refs.into_iter().collect(),
                });
            }
            Err(err) => {
                let msg = format!(
                    "failed to stage candidate {}/{}: {err:#}",
                    candidate.provider, candidate.model_id
                );
                manifest.failure_reasons.push(msg);
            }
        }
    }

    if !is_cancelled() {
        let tree_candidates: Vec<StagedCandidateInput> = manifest
            .candidates
            .iter()
            .map(|entry| StagedCandidateInput {
                relative_path: PathBuf::from(&entry.relative_path),
                sha256: entry.sha256.clone(),
                byte_len: entry.byte_len,
                is_new_model: entry.operation_type == CandidateOperationType::CreateNewModel,
            })
            .collect();

        let pre_validation = validate_staged_candidate_tree(&CandidateTreeValidationInput {
            run_id: run_id.to_string(),
            catalog_root: catalog_root.to_path_buf(),
            staging_run_dir: run_dir.clone(),
            expected_base_digest: base_identity.snapshot_digest.sha256.clone(),
            candidates: tree_candidates,
            source_receipts: all_source_receipts.to_vec(),
            manifest_complete: true,
        });

        match pre_validation {
            Ok(pre_outcome) => {
                let validation_ok = pre_outcome.validation_report.valid
                    && pre_outcome.validation_report.errors.is_empty();
                manifest.validation_passed = Some(validation_ok);
                manifest.validation_errors = pre_outcome.validation_report.errors;
                for reason in pre_outcome.blocking_reasons {
                    let is_validation_msg = !validation_ok
                        && (reason == "catalog validation reported invalid tree"
                            || reason.starts_with("catalog validation failed with ")
                            || reason.starts_with("validation error: ")
                            || reason.starts_with("... and "));
                    if !is_validation_msg && !manifest.failure_reasons.contains(&reason) {
                        manifest.failure_reasons.push(reason);
                    }
                }
            }
            Err(err) => {
                manifest.validation_passed = Some(false);
                let msg = format!("assembled tree pre-validation failed: {err:#}");
                manifest.validation_errors.push(msg);
            }
        }
    }

    let staged_candidates: Vec<String> = manifest
        .candidates
        .iter()
        .map(|entry| entry.relative_path.clone())
        .collect();

    // `None` means a cancelled run was never finalized.
    let validated = if is_cancelled() {
        None
    } else {
        Some(
            manifest
                .finalize_atomic(&staging_root)
                .context("failed to finalize candidate manifest")
                .and_then(|_| {
                    validate_staged_manifest(
                        &manifest,
                        &staging_root,
                        catalog_root,
                        all_source_receipts,
                    )
                    .context("manifest validation failed")
                }),
        )
    };

    // Last cancellation sample of a staging run. The manifest on disk, the returned status and
    // readiness, and everything main reports afterwards use this value. A signal after this line
    // arrives when the run is already decided, and is ignored.
    let cancelled = is_cancelled();

    let (mut run_status, mut reasons, mut readiness) = match validated {
        Some(Ok((_reconcile_report, outcome))) => (
            outcome.run_status,
            outcome.blocking_reasons,
            Some(outcome.readiness),
        ),
        Some(Err(err)) => {
            let msg = format!("{err:#}");
            manifest.failure_reasons.push(msg.clone());
            (RunOutcomeKind::Failed, vec![msg], None)
        }
        None => (
            RunOutcomeKind::Cancelled,
            manifest.failure_reasons.clone(),
            None,
        ),
    };
    if cancelled {
        run_status = RunOutcomeKind::Cancelled;
        readiness = None;
        reasons.insert(0, CANCELLED_REASON.to_string());
        manifest
            .failure_reasons
            .insert(0, CANCELLED_REASON.to_string());
    } else if run_status == RunOutcomeKind::NoChange && has_candidate_findings(reconciliation) {
        // Tree validation only sees staged files. Drift on existing catalog models is never staged,
        // so it must not be reported as `no_change`.
        run_status = RunOutcomeKind::Candidates;
    }

    // Without a validation decision to keep, leave an incomplete manifest that lists the staged
    // files and the reasons. This also replaces a manifest finalized just before the signal.
    let readiness = readiness.unwrap_or_else(|| {
        if let Err(err) = manifest.write_incomplete(&staging_root) {
            // A run without a manifest is not eligible either, unlike a leftover finalized one.
            let removed = fs::remove_file(run_dir.join(CANDIDATE_MANIFEST_FILENAME));
            reasons.push(format!(
                "failed to mark candidate manifest incomplete: {err:#} (manifest removed: {})",
                removed.is_ok()
            ));
        }
        PublicationReadinessDecision::NotEligible { reasons }
    });

    StagingOutcomeSummary {
        run_dir,
        isolated_dir_created: true,
        staged_candidates,
        cancelled,
        run_status,
        readiness,
    }
}

/// Refuses a run ID that already has a report directory, so that evidence from an earlier run is
/// neither overwritten nor used for a new one.
fn ensure_run_id_has_no_reports(stage_dir: &Path, run_id: &str) -> Result<()> {
    for reports_folder in REPORT_FOLDERS {
        let reports = stage_dir.join(reports_folder).join(run_id);
        match fs::symlink_metadata(&reports) {
            Ok(_) => anyhow::bail!(
                "run ID '{run_id}' was already used, its reports are in {}; choose a new --run-id",
                reports.display()
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("inspecting {}", reports.display()));
            }
        }
    }
    Ok(())
}

/// Claims `.reports/<run_id>` for this run. `create_dir` fails if the directory already exists.
fn reserve_report_dir(stage_dir: &Path, run_id: &str) -> Result<()> {
    ensure_run_id_has_no_reports(stage_dir, run_id)?;
    let folder = Path::new(REPORT_FOLDERS[0]);
    reject_symlinks_and_reparse_points(stage_dir, folder)?;
    let reports_root = stage_dir.join(folder);
    ensure_safe_subdir_step(&reports_root)?;
    let run_reports_dir = reports_root.join(run_id);
    fs::create_dir(&run_reports_dir)
        .with_context(|| format!("creating {}", run_reports_dir.display()))
}

/// Loads the source receipts from the report that belongs to `manifest`. A missing report, or one
/// that describes another run, is an error.
fn load_sibling_source_receipts(
    staging_root: &StagingRoot,
    manifest: &CandidateManifest,
) -> Result<Vec<SourceRunReceipt>> {
    let run_id = manifest.run_id.as_str();
    validate_run_id_arg(run_id)?;
    let stage_parent = staging_root
        .root()
        .parent()
        .context("staging run directory has no parent")?;
    for reports_folder in REPORT_FOLDERS {
        let rel = Path::new(reports_folder)
            .join(run_id)
            .join("scraper-report.json");
        let candidate = stage_parent.join(&rel);
        match fs::symlink_metadata(&candidate) {
            Ok(meta) => {
                reject_symlinks_and_reparse_points(stage_parent, &rel)?;
                anyhow::ensure!(
                    meta.file_type().is_file(),
                    "staged report {} is not a regular file",
                    candidate.display()
                );
                let bytes = fs::read(&candidate)
                    .with_context(|| format!("reading {}", candidate.display()))?;
                let parsed: StoredReportReceipts = serde_json::from_slice(&bytes)
                    .with_context(|| format!("parsing {}", candidate.display()))?;
                anyhow::ensure!(
                    parsed.run_id.as_deref() == Some(run_id),
                    "{} does not belong to run '{run_id}'",
                    candidate.display()
                );
                let mut reported = parsed.staged_candidates;
                reported.sort();
                let mut staged: Vec<String> = manifest
                    .candidates
                    .iter()
                    .map(|entry| entry.relative_path.clone())
                    .collect();
                staged.sort();
                anyhow::ensure!(
                    reported == staged,
                    "{} lists other staged candidates than the manifest",
                    candidate.display()
                );
                anyhow::ensure!(
                    parsed.run_status != Some(RunOutcomeKind::Cancelled),
                    "{} records a cancelled run, which is never eligible",
                    candidate.display()
                );
                let mut receipts = Vec::new();
                for provider in parsed.providers {
                    if let Some(msr) = provider.multi_source_receipt {
                        receipts.extend(msr.sources);
                    }
                }
                return Ok(receipts);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("inspecting {}", candidate.display()));
            }
        }
    }
    anyhow::bail!("no scraper-report.json found for run '{run_id}', the run did not finish")
}

fn merge_bundles_for_staging(
    bundles: &[&ModelObservationBundle],
    reconciled_lifecycle: ObservedLifecycle,
) -> Option<ModelObservationBundle> {
    if bundles.is_empty() {
        return None;
    }
    let mut sorted = bundles.to_vec();
    sorted.sort_by(|a, b| {
        (
            a.source_kind == SourceKind::LegacySpider,
            &a.source_id,
            &a.source_url,
            &a.retrieved_at,
            &a.parser_id,
        )
            .cmp(&(
                b.source_kind == SourceKind::LegacySpider,
                &b.source_id,
                &b.source_url,
                &b.retrieved_at,
                &b.parser_id,
            ))
    });

    let mut merged = sorted[0].clone();
    for other in &sorted[1..] {
        fill_opt_field(&mut merged.display_name, &other.display_name);
        fill_opt_field(&mut merged.model_family, &other.model_family);
        fill_opt_field(&mut merged.replacement, &other.replacement);
        fill_opt_field(&mut merged.context_window, &other.context_window);
        fill_opt_field(&mut merged.max_output_tokens, &other.max_output_tokens);
        fill_opt_field(&mut merged.release_date, &other.release_date);
        fill_opt_field(&mut merged.deprecation_date, &other.deprecation_date);
        fill_opt_field(&mut merged.sunset_date, &other.sunset_date);
        fill_opt_field(&mut merged.modalities, &other.modalities);
        fill_opt_field(&mut merged.parameters, &other.parameters);
        fill_opt_field(&mut merged.endpoint_family, &other.endpoint_family);
        fill_opt_field(
            &mut merged.supported_endpoint_families,
            &other.supported_endpoint_families,
        );
        fill_opt_field(&mut merged.decision_api, &other.decision_api);
        fill_opt_field(&mut merged.creator_attribution, &other.creator_attribution);
    }

    // Propagate reconciled lifecycle_status when non-conflicting (and ensure suppressed
    // retirements held as Unknown by reconciliation cannot leak into staged YAML).
    merged.lifecycle_status = match reconciled_lifecycle {
        ObservedLifecycle::Unknown => None,
        status => sorted
            .iter()
            .filter_map(|bundle| bundle.lifecycle_status.as_ref())
            .find(|field| matches!(field.state, FieldState::Known(s) if s == status))
            .cloned(),
    };

    // Merge aliases across all bundles, deduplicating deterministically.
    let mut merged_aliases: Vec<ObservedField<String>> = Vec::new();
    let mut seen_aliases: BTreeSet<String> = BTreeSet::new();
    let mut fallback_aliases: Vec<ObservedField<String>> = Vec::new();
    for bundle in &sorted {
        for field in &bundle.aliases {
            match &field.state {
                FieldState::Known(raw) => {
                    let norm = raw.trim();
                    if !norm.is_empty() && seen_aliases.insert(norm.to_string()) {
                        let mut cloned = field.clone();
                        cloned.state = FieldState::Known(norm.to_string());
                        merged_aliases.push(cloned);
                    }
                }
                FieldState::NotApplicable | FieldState::Unknown => {
                    if fallback_aliases.is_empty() {
                        fallback_aliases.push(field.clone());
                    }
                }
            }
        }
    }
    merged.aliases = if !merged_aliases.is_empty() {
        merged_aliases
    } else {
        fallback_aliases
    };

    // Merge capabilities across all bundles, deduplicating deterministically.
    let mut merged_capabilities: Vec<ObservedField<(String, bool)>> = Vec::new();
    let mut seen_capabilities: BTreeSet<(String, bool)> = BTreeSet::new();
    let mut not_applicable_cap_field: Option<ObservedField<(String, bool)>> = None;
    let mut unknown_cap_field: Option<ObservedField<(String, bool)>> = None;
    for bundle in &sorted {
        for field in &bundle.capabilities {
            match &field.state {
                FieldState::Known((raw_key, supported)) => {
                    let key = raw_key.trim();
                    if !key.is_empty() && seen_capabilities.insert((key.to_string(), *supported)) {
                        let mut cloned = field.clone();
                        cloned.state = FieldState::Known((key.to_string(), *supported));
                        merged_capabilities.push(cloned);
                    }
                }
                FieldState::NotApplicable => {
                    if not_applicable_cap_field.is_none() {
                        not_applicable_cap_field = Some(field.clone());
                    }
                }
                FieldState::Unknown => {
                    if unknown_cap_field.is_none() {
                        unknown_cap_field = Some(field.clone());
                    }
                }
            }
        }
    }
    merged.capabilities = if !merged_capabilities.is_empty() {
        merged_capabilities
    } else if let Some(unknown) = unknown_cap_field {
        vec![unknown]
    } else {
        not_applicable_cap_field.into_iter().collect()
    };

    // Merge pricing dimensions across all bundles, skipping FieldState::Unknown placeholders
    // when any bundle has FieldState::Known pricing and deduplicating identical observations.
    let mut known_pricing_fields: Vec<ObservedField<PricingDimensionObservation>> = Vec::new();
    let mut known_pricing_obs: Vec<PricingDimensionObservation> = Vec::new();
    let mut fallback_pricing_fields: Vec<ObservedField<PricingDimensionObservation>> = Vec::new();
    for bundle in &sorted {
        for field in &bundle.pricing_dimensions {
            match &field.state {
                FieldState::Known(obs) => {
                    if !known_pricing_obs.contains(obs) {
                        known_pricing_obs.push(obs.clone());
                        known_pricing_fields.push(field.clone());
                    }
                }
                FieldState::NotApplicable | FieldState::Unknown => {
                    if fallback_pricing_fields.is_empty() {
                        fallback_pricing_fields.push(field.clone());
                    }
                }
            }
        }
    }
    merged.pricing_dimensions = if !known_pricing_fields.is_empty() {
        known_pricing_fields
    } else {
        fallback_pricing_fields
    };

    Some(merged)
}

fn fill_opt_field<T: Clone>(dst: &mut Option<ObservedField<T>>, src: &Option<ObservedField<T>>) {
    let dst_known = dst
        .as_ref()
        .is_some_and(|f| matches!(f.state, FieldState::Known(_)));
    let src_known = src
        .as_ref()
        .is_some_and(|f| matches!(f.state, FieldState::Known(_)));
    if !dst_known && src_known {
        *dst = src.clone();
    }
}

fn forward_slash_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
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
                        .any(|f| f.outcome == FetchOutcome::Cancelled) =>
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
                duration_ms: None,
                failure_message: failures.remove(id),
                source_coverage: "unverified",
                multi_source_receipt: None,
                adapter_availability: None,
            })
        })
        .collect()
}

fn build_provider_reports_v2(
    registry_providers: &[serde_json::Value],
    multi_receipts: Vec<ProviderMultiSourceReceipt>,
    failures: HashMap<String, String>,
    selected_provider: &str,
    cancelled: bool,
) -> Vec<ProviderReport> {
    let mut reports = build_provider_reports(
        registry_providers,
        Vec::new(),
        failures,
        selected_provider,
        cancelled,
    );
    let mut by_provider: HashMap<String, ProviderMultiSourceReceipt> = multi_receipts
        .into_iter()
        .map(|r| (r.provider_id.clone(), r))
        .collect();
    for entry in &mut reports {
        entry.adapter_availability = Some(adapter_availability(&entry.id).as_str());
        if let Some(msr) = by_provider.remove(&entry.id) {
            entry.disposition = disposition_from_multi_receipt(&msr, cancelled).to_string();
            entry.multi_source_receipt = Some(msr);
        }
    }
    reports
}

fn disposition_from_multi_receipt(
    msr: &ProviderMultiSourceReceipt,
    cancelled: bool,
) -> &'static str {
    let has_cancelled_fetch = msr.sources.iter().any(|s| {
        s.fetches
            .iter()
            .any(|f| f.outcome == FetchOutcome::Cancelled)
    });
    if has_cancelled_fetch || (cancelled && msr.overall_outcome == SourceOutcome::NotRun) {
        return "cancelled";
    }
    match msr.overall_outcome {
        SourceOutcome::Complete => "complete",
        SourceOutcome::Partial => "partial",
        SourceOutcome::Failed => "failed",
        SourceOutcome::Blocked => "blocked",
        SourceOutcome::NoDiscovery => "no_discovery",
        SourceOutcome::Unsupported => "unsupported",
        SourceOutcome::NotRun => "not_run",
        SourceOutcome::Unverified => "unverified",
    }
}

fn is_discovery_failure_outcome(outcome: SourceOutcome) -> bool {
    matches!(
        outcome,
        SourceOutcome::Failed
            | SourceOutcome::Blocked
            | SourceOutcome::Partial
            | SourceOutcome::Unsupported
            | SourceOutcome::NotRun
            | SourceOutcome::Unverified
    )
}

/// Whether the run was interrupted, by the cancellation signal or by any recorded request.
fn run_was_cancelled(cancelled: bool, receipts: &[SourceRunReceipt]) -> bool {
    cancelled
        || receipts.iter().any(|r| {
            r.fetches
                .iter()
                .any(|f| f.outcome == FetchOutcome::Cancelled)
        })
}

fn classify_dry_run_status(
    cancelled: bool,
    dispatched_count: usize,
    receipts: &[SourceRunReceipt],
    reconciliation: &ReconciliationResult,
) -> RunOutcomeKind {
    if run_was_cancelled(cancelled, receipts) {
        return RunOutcomeKind::Cancelled;
    }
    if dispatched_count == 0 || receipts.is_empty() {
        return RunOutcomeKind::NotRun;
    }

    let all_not_run = receipts.iter().all(|r| r.outcome == SourceOutcome::NotRun);
    let all_unsupported = receipts
        .iter()
        .all(|r| r.outcome == SourceOutcome::Unsupported);
    let all_blocked = receipts.iter().all(|r| r.outcome == SourceOutcome::Blocked);
    let any_complete = receipts
        .iter()
        .any(|r| r.outcome == SourceOutcome::Complete);
    let any_no_discovery = receipts
        .iter()
        .any(|r| r.outcome == SourceOutcome::NoDiscovery);
    let any_partial = receipts.iter().any(|r| r.outcome == SourceOutcome::Partial);
    let any_non_clean = receipts.iter().any(|r| {
        matches!(
            r.outcome,
            SourceOutcome::Failed
                | SourceOutcome::Blocked
                | SourceOutcome::Partial
                | SourceOutcome::Unsupported
                | SourceOutcome::NotRun
                | SourceOutcome::Unverified
        )
    });

    if all_not_run {
        RunOutcomeKind::NotRun
    } else if all_unsupported {
        RunOutcomeKind::Unsupported
    } else if all_blocked {
        RunOutcomeKind::Blocked
    } else if any_non_clean {
        if any_complete || any_partial || any_no_discovery || !reconciliation.candidates.is_empty()
        {
            RunOutcomeKind::Partial
        } else {
            RunOutcomeKind::Failed
        }
    } else if has_candidate_findings(reconciliation) {
        RunOutcomeKind::Candidates
    } else if any_complete {
        RunOutcomeKind::NoChange
    } else {
        RunOutcomeKind::NoDiscovery
    }
}

/// Whether reconciliation found anything about catalog content that needs review, as opposed to
/// source health issues only. `Unverified` covers both: it concerns content when it names a model,
/// for example a published price for a model whose catalog pricing is unknown.
fn has_candidate_findings(reconciliation: &ReconciliationResult) -> bool {
    reconciliation.findings.iter().any(|f| {
        matches!(
            f.kind,
            DriftKind::NewProvider
                | DriftKind::NewModel
                | DriftKind::NewAlias
                | DriftKind::ModelChanged
                | DriftKind::PricingDrift
                | DriftKind::LifecycleChanged
                | DriftKind::Conflict
        ) || (f.kind == DriftKind::Unverified && f.model_id.is_some() && f.requires_human_review)
    })
}

fn print_reconciliation_summary(
    reconciliation: &ReconciliationResult,
    review_report: &ReviewQueueReport,
) {
    let mut counts: BTreeMap<DriftKind, usize> = BTreeMap::new();
    for finding in &reconciliation.findings {
        *counts.entry(finding.kind).or_insert(0) += 1;
    }
    let new_models = counts.get(&DriftKind::NewModel).copied().unwrap_or(0);
    let model_changed = counts.get(&DriftKind::ModelChanged).copied().unwrap_or(0);
    let pricing_drift = counts.get(&DriftKind::PricingDrift).copied().unwrap_or(0);
    let lifecycle_changed = counts
        .get(&DriftKind::LifecycleChanged)
        .copied()
        .unwrap_or(0);
    let conflicts = counts.get(&DriftKind::Conflict).copied().unwrap_or(0);

    println!(
        "Summary: {new_models} new models, {model_changed} changed, {pricing_drift} pricing drift, {lifecycle_changed} lifecycle changed, {conflicts} conflicts, {} review entries.",
        review_report.entries.len()
    );
}

fn print_provider_disposition_summary(reports: &[ProviderReport], total_duration_ms: u64) {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut non_complete: Vec<String> = Vec::new();
    for entry in reports {
        *counts.entry(entry.disposition.as_str()).or_insert(0) += 1;
        if matches!(
            entry.disposition.as_str(),
            "failed" | "blocked" | "partial" | "unsupported"
        ) {
            let detail = entry
                .failure_message
                .as_deref()
                .or_else(|| {
                    entry
                        .multi_source_receipt
                        .as_ref()
                        .and_then(|msr| msr.sources.iter().find_map(|s| s.error.as_deref()))
                })
                .unwrap_or("see report_json for details");
            non_complete.push(format!("{} ({}: {})", entry.id, entry.disposition, detail));
        }
    }
    let summary_parts: Vec<String> = counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
    println!(
        "Dispositions ({} providers in {}ms): {}",
        reports.len(),
        total_duration_ms,
        summary_parts.join(", ")
    );
    if !non_complete.is_empty() {
        println!("Non-complete providers: {}", non_complete.join("; "));
    }
}

/// Runs registered v2 provider adapters with bounded concurrency and shared per-origin pacing.
async fn run_all_providers_v2(
    provider: &str,
    cancellation: CancellationToken,
    cache: Option<Arc<dyn ConditionalCache>>,
    generated_at: &str,
    concurrency: usize,
) -> Result<(
    Vec<ProviderMultiSourceReceipt>,
    Vec<ModelObservationBundle>,
    HashMap<String, String>,
    HashMap<String, u64>,
    usize,
)> {
    let run_all = provider == "all";
    let targets: Vec<&'static str> = CUSTOM_PROVIDER_IDS
        .iter()
        .copied()
        .chain(SIMPLE_PROVIDERS.iter().map(|&(name, _)| name))
        .filter(|name| run_all || provider == *name)
        .collect();

    let dispatched_count = targets.len();
    if dispatched_count == 0 {
        return Ok((Vec::new(), Vec::new(), HashMap::new(), HashMap::new(), 0));
    }

    type ProviderAdapterResult = Result<(ProviderMultiSourceReceipt, Vec<ModelObservationBundle>)>;
    struct ProviderTaskOutcome {
        idx: usize,
        elapsed_ms: u64,
        result: ProviderAdapterResult,
    }
    struct OrderedProviderOutcome {
        elapsed_ms: u64,
        result: ProviderAdapterResult,
    }

    let semaphore = Arc::new(Semaphore::new(concurrency.max(1)));
    let shared_origins = SharedOriginLimiter::new();
    let mut join_set: JoinSet<ProviderTaskOutcome> = JoinSet::new();
    let mut in_flight: HashMap<tokio::task::Id, (usize, &'static str, tokio::time::Instant)> =
        HashMap::new();

    for (idx, name) in targets.iter().copied().enumerate() {
        if cancellation.is_cancelled() {
            break;
        }
        let permit = semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|err| anyhow::anyhow!("concurrency semaphore closed: {err}"))?;
        if cancellation.is_cancelled() {
            drop(permit);
            break;
        }
        println!("  Scraping {name}...");
        let cancel_clone = cancellation.clone();
        let cache_clone = cache.clone();
        let origins_clone = shared_origins.clone();
        let started = tokio::time::Instant::now();
        let abort_handle = join_set.spawn(async move {
            let _permit = permit;
            let result = run_registered_provider_v2_with_origins(
                name,
                CrawlLimits {
                    cancellation: cancel_clone,
                    ..CrawlLimits::default()
                },
                cache_clone.as_deref(),
                Some(origins_clone),
            )
            .await
            .unwrap_or_else(|| Err(anyhow::anyhow!("missing v2 adapter dispatch for '{name}'")));
            let elapsed_ms = started.elapsed().as_millis() as u64;
            ProviderTaskOutcome {
                idx,
                elapsed_ms,
                result,
            }
        });
        in_flight.insert(abort_handle.id(), (idx, name, started));
    }

    let mut ordered_results: Vec<Option<OrderedProviderOutcome>> =
        (0..targets.len()).map(|_| None).collect();

    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok(outcome) => {
                ordered_results[outcome.idx] = Some(OrderedProviderOutcome {
                    elapsed_ms: outcome.elapsed_ms,
                    result: outcome.result,
                });
            }
            Err(join_err) => {
                let task_id = join_err.id();
                if let Some((idx, name, started)) = in_flight.remove(&task_id) {
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    let message = if join_err.is_cancelled() {
                        format!("provider '{name}' task cancelled: {join_err}")
                    } else if join_err.is_panic() {
                        format!("provider '{name}' task panicked: {join_err}")
                    } else {
                        format!("provider '{name}' task failed unexpectedly: {join_err}")
                    };
                    ordered_results[idx] = Some(OrderedProviderOutcome {
                        elapsed_ms,
                        result: Err(anyhow::anyhow!(message)),
                    });
                } else {
                    tracing::error!("untracked provider task failed unexpectedly: {join_err}");
                }
            }
        }
    }

    let mut receipts = Vec::new();
    let mut bundles = Vec::new();
    let mut failures = HashMap::new();
    let mut durations = HashMap::new();

    for (idx, item) in ordered_results.into_iter().enumerate() {
        let name = targets[idx];
        let Some(outcome) = item else {
            let msg = "cancelled before dispatch".to_string();
            failures.insert(name.to_string(), msg.clone());
            receipts.push(dispatch_multi_receipt(
                name,
                generated_at,
                SourceOutcome::NotRun,
                msg,
            ));
            continue;
        };
        durations.insert(name.to_string(), outcome.elapsed_ms);
        match outcome.result {
            Ok((multi_receipt, provider_bundles)) => {
                receipts.push(multi_receipt);
                bundles.extend(provider_bundles);
            }
            Err(error) => {
                let msg = error.to_string();
                failures.insert(name.to_string(), msg.clone());
                receipts.push(dispatch_multi_receipt(
                    name,
                    generated_at,
                    SourceOutcome::Failed,
                    msg,
                ));
            }
        }
    }

    Ok((receipts, bundles, failures, durations, dispatched_count))
}

/// Synthetic receipt for a provider whose adapter returned no receipt of its own.
fn dispatch_multi_receipt(
    provider: &str,
    retrieved_at: &str,
    outcome: SourceOutcome,
    error: String,
) -> ProviderMultiSourceReceipt {
    ProviderMultiSourceReceipt::from_sources(
        provider,
        vec![SourceRunReceipt {
            source_id: format!("dispatch:{provider}"),
            provider_id: provider.to_string(),
            source_url: String::new(),
            source_kind: SourceKind::LegacySpider,
            parser_id: format!("dispatch:{provider}"),
            parser_version: "1".to_string(),
            outcome,
            coverage_claim: SourceCoverageClaim::Unverified,
            retrieved_at: retrieved_at.to_string(),
            fetches: Vec::new(),
            discovered_models: 0,
            warnings: Vec::new(),
            error: Some(error),
        }],
        0,
    )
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

fn validate_run_id_arg(run_id: &str) -> Result<()> {
    anyhow::ensure!(!run_id.is_empty(), "--run-id must not be empty");
    anyhow::ensure!(
        run_id.len() <= 120,
        "--run-id exceeds 120 bytes: {} bytes",
        run_id.len()
    );
    anyhow::ensure!(
        run_id != "." && run_id != ".." && !run_id.contains(".."),
        "--run-id must not contain traversal segments"
    );
    anyhow::ensure!(
        !run_id.starts_with(char::is_whitespace)
            && !run_id.ends_with(char::is_whitespace)
            && !run_id.starts_with('.')
            && !run_id.ends_with('.'),
        "--run-id must not have leading/trailing whitespace or dots"
    );
    anyhow::ensure!(
        run_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
        "--run-id contains invalid characters; only [A-Za-z0-9._-] allowed"
    );
    let dir_name = format!("run-{run_id}");
    anyhow::ensure!(
        !is_windows_reserved_device_name(&dir_name),
        "--run-id produces a reserved Windows device name"
    );
    Ok(())
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    if stem.eq_ignore_ascii_case("CON")
        || stem.eq_ignore_ascii_case("PRN")
        || stem.eq_ignore_ascii_case("AUX")
        || stem.eq_ignore_ascii_case("NUL")
    {
        return true;
    }

    if stem.len() == 4 {
        let bytes = stem.as_bytes();
        let digit = bytes[3];
        if (b'1'..=b'9').contains(&digit) {
            let prefix = &stem[..3];
            return prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT");
        }
    }

    false
}

fn utc_now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn default_run_id(rfc3339: &str) -> String {
    let ts: String = rfc3339
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    format!("{ts}-{}", std::process::id())
}

fn write_output_file(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating parent directory {}", parent.display()))?;
    }
    fs::write(path, contents).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

fn write_staged_reports(
    stage_dir: &Path,
    catalog_root: &Path,
    run_id: &str,
    report_json: &str,
    review_json: &str,
    review_summary: &str,
) -> Result<PathBuf> {
    validate_run_id_arg(run_id)?;
    anyhow::ensure!(
        !is_windows_reserved_device_name(run_id),
        "--run-id '{}' is a reserved Windows device name",
        run_id
    );
    verify_stage_dir_isolated_and_safe(stage_dir, catalog_root)?;

    let rel_reports_root = Path::new(".reports");
    reject_symlinks_and_reparse_points(stage_dir, rel_reports_root)?;
    let reports_root = stage_dir.join(rel_reports_root);
    ensure_safe_subdir_step(&reports_root)?;

    let rel_run_reports = rel_reports_root.join(run_id);
    reject_symlinks_and_reparse_points(stage_dir, &rel_run_reports)?;
    let run_reports_dir = reports_root.join(run_id);
    ensure_safe_subdir_step(&run_reports_dir)?;

    reject_symlinks_and_reparse_points(stage_dir, &rel_run_reports)?;
    let canon_reports = fs::canonicalize(&run_reports_dir)
        .with_context(|| format!("canonicalizing {}", run_reports_dir.display()))?;
    let canon_catalog = resolve_with_existing_canonical_anchors(catalog_root)?;
    anyhow::ensure!(
        !paths_overlap(&normalize_lexical_only(&canon_reports)?, &canon_catalog),
        "staged reports path {} (resolved {}) must not overlap catalog root {}",
        run_reports_dir.display(),
        canon_reports.display(),
        catalog_root.display()
    );

    write_atomic_replace(
        &run_reports_dir,
        "scraper-report.json",
        report_json.as_bytes(),
    )?;
    write_atomic_replace(
        &run_reports_dir,
        "review-queue.json",
        review_json.as_bytes(),
    )?;
    write_atomic_replace(
        &run_reports_dir,
        "review-summary.md",
        review_summary.as_bytes(),
    )?;
    Ok(run_reports_dir)
}

fn verify_stage_dir_isolated_and_safe(stage_dir: &Path, catalog_root: &Path) -> Result<()> {
    anyhow::ensure!(
        !stage_dir.as_os_str().is_empty(),
        "staging directory path must not be empty"
    );
    anyhow::ensure!(
        !catalog_root.as_os_str().is_empty(),
        "catalog root path must not be empty"
    );

    let lex_stage = to_absolute_lexical(stage_dir)?;
    let lex_catalog = to_absolute_lexical(catalog_root)?;
    anyhow::ensure!(
        !paths_overlap(&lex_stage, &lex_catalog),
        "staging path {} must not be equal to, inside, or an ancestor of catalog root {} (lexical)",
        lex_stage.display(),
        lex_catalog.display()
    );

    let stage_meta = fs::symlink_metadata(stage_dir)
        .with_context(|| format!("inspecting staging directory {}", stage_dir.display()))?;
    reject_symlink_or_reparse_meta(stage_dir, &stage_meta)?;
    anyhow::ensure!(
        stage_meta.file_type().is_dir(),
        "staging path {} is not a directory",
        stage_dir.display()
    );

    match fs::symlink_metadata(catalog_root) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(catalog_root, &meta)?;
            anyhow::ensure!(
                meta.file_type().is_dir(),
                "catalog root {} is not a directory",
                catalog_root.display()
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err)
                .with_context(|| format!("inspecting catalog root {}", catalog_root.display()));
        }
    }

    let canon_stage = resolve_with_existing_canonical_anchors(stage_dir)?;
    let canon_catalog = resolve_with_existing_canonical_anchors(catalog_root)?;
    anyhow::ensure!(
        !paths_overlap(&canon_stage, &canon_catalog),
        "staging path {} (resolved {}) must not be equal to, inside, or an ancestor of catalog root {} (resolved {})",
        stage_dir.display(),
        canon_stage.display(),
        catalog_root.display(),
        canon_catalog.display()
    );

    Ok(())
}

fn ensure_safe_subdir_step(dir: &Path) -> Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            reject_symlink_or_reparse_meta(dir, &meta)?;
            anyhow::ensure!(
                meta.file_type().is_dir(),
                "expected directory at {}, found non-directory",
                dir.display()
            );
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(dir) {
                Ok(()) => {}
                Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_err) => {
                    return Err(create_err)
                        .with_context(|| format!("creating directory {}", dir.display()));
                }
            }
            let meta = fs::symlink_metadata(dir)
                .with_context(|| format!("verifying directory {}", dir.display()))?;
            reject_symlink_or_reparse_meta(dir, &meta)?;
            anyhow::ensure!(
                meta.file_type().is_dir(),
                "expected directory at {}, found non-directory",
                dir.display()
            );
            Ok(())
        }
        Err(err) => Err(err).with_context(|| format!("inspecting directory {}", dir.display())),
    }
}

fn reject_symlink_or_reparse_meta(path: &Path, meta: &fs::Metadata) -> Result<()> {
    if meta.file_type().is_symlink() {
        anyhow::bail!("refusing symlink at {}", path.display());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            anyhow::bail!(
                "refusing Windows reparse point / junction at {}",
                path.display()
            );
        }
    }
    Ok(())
}

fn to_absolute_raw(path: &Path) -> Result<PathBuf> {
    anyhow::ensure!(!path.as_os_str().is_empty(), "path must not be empty");
    if let Some(s) = path.to_str() {
        anyhow::ensure!(!s.contains('\0'), "path contains NUL byte");
    }
    #[cfg(windows)]
    {
        let mut comps = path.components();
        if let Some(Component::Prefix(_)) = comps.next() {
            anyhow::ensure!(
                matches!(comps.next(), Some(Component::RootDir)),
                "ambiguous drive-relative path without root is not supported: {}",
                path.display()
            );
        }
    }
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()
            .context("reading current working directory")?
            .join(path))
    }
}

fn to_absolute_lexical(path: &Path) -> Result<PathBuf> {
    let abs_raw = to_absolute_raw(path)?;
    normalize_lexical_only(&abs_raw)
}

fn normalize_lexical_only(path: &Path) -> Result<PathBuf> {
    let mut prefix: Option<std::path::PrefixComponent<'_>> = None;
    let mut has_root = false;
    let mut segments: Vec<&std::ffi::OsStr> = Vec::new();

    for comp in path.components() {
        match comp {
            Component::Prefix(p) => prefix = Some(p),
            Component::RootDir => has_root = true,
            Component::CurDir => {}
            Component::ParentDir => {
                segments.pop();
            }
            Component::Normal(s) => segments.push(s),
        }
    }

    let mut out = build_root_pathbuf(prefix, has_root);
    for seg in segments {
        out.push(seg);
    }
    Ok(out)
}

fn resolve_with_existing_canonical_anchors(path: &Path) -> Result<PathBuf> {
    let abs_raw = to_absolute_raw(path)?;
    let mut cur = PathBuf::new();
    let mut nonexistent_depth = 0usize;
    #[cfg(windows)]
    let mut pending_prefix: Option<std::path::Prefix<'_>> = None;

    for comp in abs_raw.components() {
        match comp {
            Component::Prefix(p) => {
                #[cfg(windows)]
                {
                    pending_prefix = Some(p.kind());
                }
                #[cfg(not(windows))]
                {
                    cur.push(p.as_os_str());
                }
            }
            Component::RootDir => {
                #[cfg(windows)]
                {
                    cur = match pending_prefix.take() {
                        Some(p) => prefix_to_pathbuf(p, true),
                        None => PathBuf::from(std::path::MAIN_SEPARATOR_STR),
                    };
                }
                #[cfg(not(windows))]
                {
                    cur.push(comp.as_os_str());
                }
            }
            Component::CurDir => {}
            Component::Normal(seg) => {
                #[cfg(windows)]
                if let Some(p) = pending_prefix.take() {
                    cur = prefix_to_pathbuf(p, false);
                }
                cur.push(seg);
                if nonexistent_depth > 0 {
                    nonexistent_depth += 1;
                } else {
                    match fs::symlink_metadata(&cur) {
                        Ok(_) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            nonexistent_depth = 1;
                        }
                        Err(err) => {
                            return Err(err).with_context(|| {
                                format!("inspecting path component {}", cur.display())
                            });
                        }
                    }
                }
            }
            Component::ParentDir => {
                if nonexistent_depth > 0 {
                    cur.pop();
                    nonexistent_depth -= 1;
                } else {
                    let canon = fs::canonicalize(&cur)
                        .with_context(|| format!("canonicalizing {}", cur.display()))?;
                    cur = normalize_lexical_only(&canon)?;
                    cur.pop();
                }
            }
        }
    }

    if nonexistent_depth == 0 {
        let canon =
            fs::canonicalize(&cur).with_context(|| format!("canonicalizing {}", cur.display()))?;
        return normalize_lexical_only(&canon);
    }

    let mut tail: Vec<OsString> = Vec::with_capacity(nonexistent_depth);
    for _ in 0..nonexistent_depth {
        let name = cur
            .file_name()
            .with_context(|| format!("missing path tail segment on {}", cur.display()))?;
        tail.push(name.to_os_string());
        anyhow::ensure!(
            cur.pop(),
            "failed to pop non-existent tail from {}",
            cur.display()
        );
    }

    let canon = fs::canonicalize(&cur)
        .with_context(|| format!("canonicalizing ancestor {}", cur.display()))?;
    let mut resolved = normalize_lexical_only(&canon)?;
    for seg in tail.into_iter().rev() {
        resolved.push(seg);
    }
    Ok(resolved)
}

fn build_root_pathbuf(prefix: Option<std::path::PrefixComponent<'_>>, has_root: bool) -> PathBuf {
    match prefix {
        #[cfg(windows)]
        Some(p) => prefix_to_pathbuf(p.kind(), has_root),
        #[cfg(not(windows))]
        Some(p) => {
            let mut out = PathBuf::from(p.as_os_str());
            if has_root {
                out.push(std::path::MAIN_SEPARATOR_STR);
            }
            out
        }
        None => {
            if has_root {
                PathBuf::from(std::path::MAIN_SEPARATOR_STR)
            } else {
                PathBuf::new()
            }
        }
    }
}

#[cfg(windows)]
fn prefix_to_pathbuf(prefix: std::path::Prefix<'_>, has_root: bool) -> PathBuf {
    use std::path::Prefix;
    match prefix {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
            let letter = (drive as char).to_ascii_uppercase();
            if has_root {
                PathBuf::from(format!("{letter}:\\"))
            } else {
                PathBuf::from(format!("{letter}:"))
            }
        }
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let s = server.to_string_lossy();
            let sh = share.to_string_lossy();
            if has_root {
                PathBuf::from(format!("\\\\{s}\\{sh}\\"))
            } else {
                PathBuf::from(format!("\\\\{s}\\{sh}"))
            }
        }
        Prefix::Verbatim(rest) => {
            let r = rest.to_string_lossy();
            if has_root {
                PathBuf::from(format!("\\\\?\\{r}\\"))
            } else {
                PathBuf::from(format!("\\\\?\\{r}"))
            }
        }
        Prefix::DeviceNS(dev) => {
            let d = dev.to_string_lossy();
            if has_root {
                PathBuf::from(format!("\\\\.\\{d}\\"))
            } else {
                PathBuf::from(format!("\\\\.\\{d}"))
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum NormalizedComp {
    Root,
    #[cfg(windows)]
    Prefix(String),
    #[cfg(any(windows, target_os = "macos"))]
    NormalCi(String),
    #[cfg(not(any(windows, target_os = "macos")))]
    NormalCs(OsString),
}

fn comparable_components(path: &Path) -> Vec<NormalizedComp> {
    path.components()
        .filter_map(|comp| match comp {
            #[cfg(windows)]
            Component::Prefix(p) => Some(NormalizedComp::Prefix(
                p.as_os_str().to_string_lossy().to_lowercase(),
            )),
            #[cfg(not(windows))]
            Component::Prefix(_) => None,
            Component::RootDir => Some(NormalizedComp::Root),
            Component::Normal(s) => {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    Some(NormalizedComp::NormalCi(s.to_string_lossy().to_lowercase()))
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    Some(NormalizedComp::NormalCs(s.to_os_string()))
                }
            }
            Component::CurDir | Component::ParentDir => None,
        })
        .collect()
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let ca = comparable_components(a);
    let cb = comparable_components(b);
    if ca.len() <= cb.len() {
        ca == cb[..ca.len()]
    } else {
        cb == ca[..cb.len()]
    }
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

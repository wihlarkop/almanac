use almanac_scraper::catalog::{CatalogSnapshot, load_catalog_snapshot};
use almanac_scraper::engine::{CrawlLimits, FetchOutcome, RunReceipt, RunStatus};
use almanac_scraper::http_cache::{BoundedDiskConditionalCache, ConditionalCache};
use almanac_scraper::manifest::{
    BaseIdentity, CANDIDATE_MANIFEST_FILENAME, CandidateManifest, CandidateManifestEntry,
    CandidateOperationType, capture_base_identity,
};
use almanac_scraper::observation::{FieldState, ModelObservationBundle, ObservedField};
use almanac_scraper::reconcile::{DriftKind, ReconciliationResult, reconcile_observations};
use almanac_scraper::registry::{
    CUSTOM_PROVIDER_IDS, SIMPLE_PROVIDERS, adapter_availability, run_registered_provider_v2,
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
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tokio_util::sync::CancellationToken;

#[derive(Parser, Debug)]
#[command(
    name = "scraper",
    about = "Scrape AI provider docs pages and reconcile against the model catalog"
)]
struct Args {
    /// Provider name to scrape, or "all" to run every provider sequentially.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    multi_source_receipt: Option<ProviderMultiSourceReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    adapter_availability: Option<&'static str>,
}

#[derive(Serialize)]
struct Report {
    schema_version: u8,
    source_coverage: &'static str,
    providers: Vec<ProviderReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_status: Option<RunOutcomeKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    readiness: Option<PublicationReadinessDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    staging_run_dir: Option<String>,
}

#[derive(Deserialize)]
struct StoredReportReceipts {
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
    outcome: Option<CandidateValidationOutcome>,
    staging_failed: bool,
    error_message: Option<String>,
}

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

    let cache = match &args.cache_dir {
        Some(path) => match BoundedDiskConditionalCache::with_defaults(path) {
            Ok(cache) => Some(cache),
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

    let cache_ref: Option<&dyn ConditionalCache> =
        cache.as_ref().map(|c| c as &dyn ConditionalCache);
    let (multi_receipts, all_bundles, failures, dispatched_count) = match run_all_providers_v2(
        &args.provider,
        cancellation.clone(),
        cache_ref,
        &generated_at,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            eprintln!("Error running provider adapters: {err:#}");
            return ExitCode::from(3);
        }
    };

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

    let provider_reports = build_provider_reports_v2(
        registry_providers,
        multi_receipts,
        failures,
        &args.provider,
        cancellation.is_cancelled(),
    );

    for entry in &provider_reports {
        if let Some(msr) = &entry.multi_source_receipt {
            let fetch_count: usize = msr.sources.iter().map(|s| s.fetches.len()).sum();
            println!(
                "Provider {}: {}; {} observations; {} fetches across {} source(s)",
                entry.id,
                entry.disposition,
                msr.observations_count,
                fetch_count,
                msr.sources.len()
            );
        } else if let Some(r) = &entry.receipt {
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
        ))
    } else {
        None
    };

    let (run_status, readiness, staging_run_dir) = if let Some(ref staged) = staging_summary {
        let status = staged
            .outcome
            .as_ref()
            .map(|o| o.run_status)
            .unwrap_or_else(|| {
                classify_dry_run_status(
                    cancellation.is_cancelled(),
                    dispatched_count,
                    &all_source_receipts,
                    &reconciliation,
                )
            });
        let ready = staged.outcome.as_ref().map(|o| o.readiness.clone());
        (
            Some(status),
            ready,
            Some(staged.run_dir.display().to_string()),
        )
    } else {
        let status = classify_dry_run_status(
            cancellation.is_cancelled(),
            dispatched_count,
            &all_source_receipts,
            &reconciliation,
        );
        (Some(status), None, None)
    };

    let report_payload = Report {
        schema_version: 1,
        source_coverage: "unverified",
        providers: provider_reports,
        run_id: Some(run_id.clone()),
        run_status,
        readiness,
        staging_run_dir,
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
        && !report_json_str.is_empty()
        && !review_json_str.is_empty()
    {
        match write_staged_reports(
            stage_dir,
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

    if has_discovery_failure {
        return ExitCode::from(3);
    }

    if let Some(staged) = staging_summary {
        if let Some(ref err) = staged.error_message {
            eprintln!("Error during staging/validation: {err}");
        }
        let not_eligible = staged.staging_failed
            || matches!(
                staged.outcome.as_ref().map(|o| &o.readiness),
                Some(PublicationReadinessDecision::NotEligible { .. }) | None
            );
        if not_eligible {
            return ExitCode::from(4);
        }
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

    let source_receipts = match load_sibling_source_receipts(&staging_root, &manifest.run_id) {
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
) -> StagingOutcomeSummary {
    let mut staging_root = match StagingRoot::create_isolated(stage_dir, catalog_root, run_id) {
        Ok(root) => root,
        Err(err) => {
            return StagingOutcomeSummary {
                run_dir: stage_dir.join(format!("run-{run_id}")),
                outcome: None,
                staging_failed: true,
                error_message: Some(format!("failed to create isolated staging root: {err:#}")),
            };
        }
    };
    let run_dir = staging_root.root().to_path_buf();
    let models_dir = catalog_root.join("models");

    let mut manifest =
        CandidateManifest::new_incomplete(run_id, base_identity.clone(), effective_scope.to_vec());
    if let Err(err) = manifest.write_incomplete(&staging_root) {
        return StagingOutcomeSummary {
            run_dir,
            outcome: None,
            staging_failed: true,
            error_message: Some(format!("failed to write incomplete manifest: {err:#}")),
        };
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
                manifest.failure_reasons.push(format!(
                    "source '{}' ({}) ended with outcome '{}'{}",
                    receipt.source_id, receipt.provider_id, receipt.outcome, detail
                ));
            }
        }
    }

    let mut staging_errors = Vec::new();
    for candidate in &reconciliation.candidates {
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
        let Some(merged_bundle) = merge_bundles_for_staging(&matching_bundles) else {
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
                staging_errors.push(msg.clone());
                manifest.failure_reasons.push(msg);
            }
        }
    }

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
            manifest.validation_passed = Some(
                pre_outcome.validation_report.valid
                    && pre_outcome.validation_report.errors.is_empty(),
            );
            manifest.validation_errors = pre_outcome.validation_report.errors;
        }
        Err(err) => {
            manifest.validation_passed = Some(false);
            let msg = format!("assembled tree pre-validation failed: {err:#}");
            manifest.validation_errors.push(msg.clone());
            staging_errors.push(msg);
        }
    }

    if let Err(err) = manifest.finalize_atomic(&staging_root) {
        return StagingOutcomeSummary {
            run_dir,
            outcome: None,
            staging_failed: true,
            error_message: Some(format!("failed to finalize candidate manifest: {err:#}")),
        };
    }

    match validate_staged_manifest(&manifest, &staging_root, catalog_root, all_source_receipts) {
        Ok((_reconcile_report, outcome)) => {
            let staging_failed = !staging_errors.is_empty();
            let error_message = if !staging_errors.is_empty() {
                Some(staging_errors.join("; "))
            } else if let PublicationReadinessDecision::NotEligible { ref reasons } =
                outcome.readiness
            {
                Some(reasons.join("; "))
            } else {
                None
            };
            println!(
                "Staged {} candidate(s) in {} (status: {}, readiness: {:?}).",
                manifest.candidates.len(),
                run_dir.display(),
                outcome.run_status,
                outcome.readiness
            );
            StagingOutcomeSummary {
                run_dir,
                outcome: Some(outcome),
                staging_failed,
                error_message,
            }
        }
        Err(err) => StagingOutcomeSummary {
            run_dir,
            outcome: None,
            staging_failed: true,
            error_message: Some(format!("manifest validation failed: {err:#}")),
        },
    }
}

fn load_sibling_source_receipts(
    staging_root: &StagingRoot,
    run_id: &str,
) -> Result<Vec<SourceRunReceipt>> {
    if validate_run_id_arg(run_id).is_err() {
        return Ok(Vec::new());
    }
    let Some(stage_parent) = staging_root.root().parent() else {
        return Ok(Vec::new());
    };
    for reports_folder in [".reports", "reports"] {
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
    Ok(Vec::new())
}

fn merge_bundles_for_staging(
    bundles: &[&ModelObservationBundle],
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
        fill_opt_field(&mut merged.lifecycle_status, &other.lifecycle_status);
        fill_opt_field(&mut merged.release_date, &other.release_date);
        fill_opt_field(&mut merged.deprecation_date, &other.deprecation_date);
        fill_opt_field(&mut merged.sunset_date, &other.sunset_date);
        fill_opt_field(&mut merged.modalities, &other.modalities);
        fill_opt_field(&mut merged.parameters, &other.parameters);
        fill_opt_field(&mut merged.endpoint_family, &other.endpoint_family);
        fill_opt_field(&mut merged.creator_attribution, &other.creator_attribution);
        if merged.aliases.is_empty() && !other.aliases.is_empty() {
            merged.aliases = other.aliases.clone();
        }
        if merged.capabilities.is_empty() && !other.capabilities.is_empty() {
            merged.capabilities = other.capabilities.clone();
        }
        if merged.pricing_dimensions.is_empty() && !other.pricing_dimensions.is_empty() {
            merged.pricing_dimensions = other.pricing_dimensions.clone();
        }
    }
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

fn classify_dry_run_status(
    cancelled: bool,
    dispatched_count: usize,
    receipts: &[SourceRunReceipt],
    reconciliation: &ReconciliationResult,
) -> RunOutcomeKind {
    if cancelled
        || receipts.iter().any(|r| {
            r.fetches
                .iter()
                .any(|f| f.outcome == FetchOutcome::Cancelled)
        })
    {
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
        if any_complete || any_no_discovery || !reconciliation.candidates.is_empty() {
            RunOutcomeKind::Partial
        } else {
            RunOutcomeKind::Failed
        }
    } else if reconciliation.findings.iter().any(|f| {
        matches!(
            f.kind,
            DriftKind::NewProvider
                | DriftKind::NewModel
                | DriftKind::NewAlias
                | DriftKind::ModelChanged
                | DriftKind::PricingDrift
                | DriftKind::LifecycleChanged
                | DriftKind::Conflict
        )
    }) {
        RunOutcomeKind::Candidates
    } else if any_complete {
        RunOutcomeKind::NoChange
    } else {
        RunOutcomeKind::NoDiscovery
    }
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

/// Runs registered v2 provider adapters sequentially — one provider at a time, no parallelism.
async fn run_all_providers_v2(
    provider: &str,
    cancellation: CancellationToken,
    cache: Option<&dyn ConditionalCache>,
    generated_at: &str,
) -> Result<(
    Vec<ProviderMultiSourceReceipt>,
    Vec<ModelObservationBundle>,
    HashMap<String, String>,
    usize,
)> {
    let mut receipts = Vec::new();
    let mut bundles = Vec::new();
    let mut failures = HashMap::new();
    let mut dispatched_count = 0usize;
    let run_all = provider == "all";

    for name in CUSTOM_PROVIDER_IDS
        .iter()
        .copied()
        .chain(SIMPLE_PROVIDERS.iter().map(|&(name, _)| name))
    {
        if (run_all || provider == name) && !cancellation.is_cancelled() {
            dispatched_count += 1;
            println!("  Scraping {name}...");
            let result = run_registered_provider_v2(
                name,
                CrawlLimits {
                    cancellation: cancellation.clone(),
                    ..CrawlLimits::default()
                },
                cache,
            )
            .await
            .ok_or_else(|| anyhow::anyhow!("missing v2 adapter dispatch for '{name}'"))?;

            match result {
                Ok((multi_receipt, provider_bundles)) => {
                    receipts.push(multi_receipt);
                    bundles.extend(provider_bundles);
                }
                Err(error) => {
                    let msg = error.to_string();
                    failures.insert(name.to_string(), msg.clone());
                    receipts.push(failed_multi_receipt(name, generated_at, msg));
                }
            }
        }
    }
    Ok((receipts, bundles, failures, dispatched_count))
}

fn failed_multi_receipt(
    provider: &str,
    retrieved_at: &str,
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
            outcome: SourceOutcome::Failed,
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
    let stem = dir_name.split('.').next().unwrap_or(&dir_name);
    let reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    anyhow::ensure!(
        !reserved,
        "--run-id produces a reserved Windows device name"
    );
    Ok(())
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
    run_id: &str,
    report_json: &str,
    review_json: &str,
    review_summary: &str,
) -> Result<PathBuf> {
    let run_reports_dir = stage_dir.join(".reports").join(run_id);
    fs::create_dir_all(&run_reports_dir).with_context(|| {
        format!(
            "creating staged reports directory {}",
            run_reports_dir.display()
        )
    })?;
    let rel_reports = Path::new(".reports").join(run_id);
    reject_symlinks_and_reparse_points(stage_dir, &rel_reports)?;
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

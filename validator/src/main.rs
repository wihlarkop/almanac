mod catalog_diff;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

use almanac_scraper::{
    catalog::{CatalogEntry, PricingState},
    catalog_validate::{
        CatalogValidationOptions, RegistryProviderInput, ValidationEvent, days_between,
        load_and_validate_providers, load_schema, load_yaml, parse_yaml_str, today_date_string,
        validate_catalog_tree_detailed,
    },
    registry::{CUSTOM_PROVIDER_IDS, SIMPLE_PROVIDERS},
};
use anyhow::{Context, Result};
use serde::Serialize;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("validator/ must have a parent directory")
        .to_path_buf()
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
struct FreshnessStats {
    total_models: usize,
    stale_models: usize,
    missing_pricing: usize,
    missing_last_verified: usize,
}

fn report_error(errors: &mut Vec<String>, message: String) {
    println!("  \u{2717} {message}");
    errors.push(message);
}

fn report_warning(message: &str) {
    println!("  \u{26a0} {message}");
}

fn print_events(events: &[ValidationEvent]) {
    for event in events {
        match event {
            ValidationEvent::Ok(msg) => println!("  \u{2713} {msg}"),
            ValidationEvent::Error(msg) => println!("  \u{2717} {msg}"),
            ValidationEvent::Warning(msg) => report_warning(msg),
        }
    }
}

#[cfg(test)]
fn freshness_stats(
    models: &[serde_json::Value],
    today: &str,
    stale_after_days: i64,
) -> FreshnessStats {
    let mut stats = FreshnessStats {
        total_models: models.len(),
        stale_models: 0,
        missing_pricing: 0,
        missing_last_verified: 0,
    };

    for model in models {
        if model["pricing"].as_object().is_none() {
            stats.missing_pricing += 1;
        }

        match model["last_verified"].as_str() {
            None => stats.missing_last_verified += 1,
            Some(last_verified) => {
                if days_between(last_verified, today).unwrap_or(0) > stale_after_days {
                    stats.stale_models += 1;
                }
            }
        }
    }

    stats
}

// --- URL reachability ---

enum UrlStatus {
    Ok(u16),
    HttpError(u16),
    NetworkError(String),
}

fn check_url(agent: &ureq::Agent, url: &str) -> UrlStatus {
    match agent.head(url).call() {
        Ok(resp) => UrlStatus::Ok(resp.status().as_u16()),
        Err(ureq::Error::StatusCode(code)) => UrlStatus::HttpError(code),
        Err(e) => UrlStatus::NetworkError(e.to_string()),
    }
}

fn run_url_checks(index: &BTreeMap<String, Vec<String>>) {
    println!(
        "\nChecking source URL reachability ({} unique URLs)...",
        index.len()
    );

    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .build(),
    );

    let mut ok = 0usize;
    let mut warn = 0usize;

    for (url, files) in index {
        let refs = if files.len() == 1 {
            files[0].clone()
        } else {
            format!("{} and {} more", files[0], files.len() - 1)
        };

        match check_url(&agent, url) {
            UrlStatus::Ok(code) => {
                println!("  \u{2713} {url} ({code})");
                ok += 1;
            }
            UrlStatus::HttpError(code) => {
                println!("  \u{26a0} {url} — HTTP {code} [{refs}]");
                warn += 1;
            }
            UrlStatus::NetworkError(msg) => {
                println!("  \u{26a0} {url} — {msg} [{refs}]");
                warn += 1;
            }
        }
    }

    println!(
        "\nURL check: {ok}/{} reachable, {warn} unreachable (warnings only, not counted as errors)",
        index.len()
    );
}

/// Mirrors the API's `pricing_is_missing` for catalogs that pass validation, which rejects
/// `published` or `free` records without the pricing data to back them.
fn pricing_is_missing(model: &serde_json::Value) -> bool {
    let entry = CatalogEntry {
        pricing: serde_json::from_value(model["pricing"].clone()).unwrap_or_default(),
        pricing_state: serde_json::from_value(model["pricing_state"].clone()).unwrap_or_default(),
        ..Default::default()
    };
    let has_published_offer = model["pricing_offers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|offer| offer["components"].as_array())
        .flatten()
        .any(|component| component["state"] == "published");

    matches!(
        entry.effective_pricing_state(),
        PricingState::Unknown | PricingState::NotPublished
    ) && !has_published_offer
}

fn print_catalog_summary(
    models: &[serde_json::Value],
    provider_count: usize,
    alias_count: usize,
    today: &str,
) {
    let total = models.len();
    let sep = "\u{2500}".repeat(48);

    // status counts
    let mut by_status: BTreeMap<&str, usize> = BTreeMap::new();
    for m in models {
        *by_status
            .entry(m["status"].as_str().unwrap_or("unknown"))
            .or_default() += 1;
    }

    // per-provider counts
    let mut by_provider: BTreeMap<&str, usize> = BTreeMap::new();
    for m in models {
        *by_provider
            .entry(m["provider"].as_str().unwrap_or("unknown"))
            .or_default() += 1;
    }

    // coverage
    let missing_pricing = models.iter().filter(|m| pricing_is_missing(m)).count();
    let with_context = models
        .iter()
        .filter(|m| m["context_window"].as_u64().is_some())
        .count();
    let stale = models
        .iter()
        .filter(|m| {
            m["last_verified"]
                .as_str()
                .and_then(|d| days_between(d, today))
                .unwrap_or(0)
                > 90
        })
        .count();
    let missing_verified = models
        .iter()
        .filter(|m| m["last_verified"].as_str().is_none())
        .count();
    // Stub: scraper-generated entry with placeholder context/token values,
    // indicating no human verification of the model's real specs yet.
    let stubs = models
        .iter()
        .filter(|m| {
            m["confidence"].as_str() == Some("inferred")
                && m["context_window"].as_u64() == Some(4096)
                && m["max_output_tokens"].as_u64() == Some(4096)
        })
        .count();

    println!("\n{sep}");
    println!("Catalog Summary");
    println!("{sep}");
    println!("  Providers : {provider_count:>4}");
    println!("  Models    : {total:>4}");
    println!("  Aliases   : {alias_count:>4}");

    println!("\n  By status");
    for (status, count) in &by_status {
        println!("    {status:<16}: {count:>4}");
    }

    println!("\n  By provider");
    for (provider, count) in &by_provider {
        println!("    {provider:<16}: {count:>4}");
    }

    let pct = |n: usize| (n * 100).checked_div(total).unwrap_or(0);
    println!("\n  Coverage");
    println!(
        "    {:<24}: {:>4} / {total}  ({:>3}%)",
        "missing pricing",
        missing_pricing,
        pct(missing_pricing)
    );
    println!(
        "    {:<24}: {:>4} / {total}  ({:>3}%)",
        "with context window",
        with_context,
        pct(with_context)
    );
    println!(
        "    {:<24}: {:>4} / {total}  ({:>3}%)",
        "stale > 90 days",
        stale,
        pct(stale)
    );
    println!(
        "    {:<24}: {:>4} / {total}  ({:>3}%)",
        "missing last_verified",
        missing_verified,
        pct(missing_verified)
    );
    println!(
        "    {:<24}: {:>4} / {total}  ({:>3}%)",
        "stubs (need enrichment)",
        stubs,
        pct(stubs)
    );
    println!("{sep}");
}

struct CliOptions {
    check_urls: bool,
    check_registry: bool,
    write_registry: bool,
    write_workflow: bool,
}

fn parse_cli_options() -> Result<CliOptions> {
    let mut opts = CliOptions {
        check_urls: false,
        check_registry: false,
        write_registry: false,
        write_workflow: false,
    };
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--check-urls" => opts.check_urls = true,
            "--check-registry" => opts.check_registry = true,
            "--write-registry" => opts.write_registry = true,
            "--write-workflow" => opts.write_workflow = true,
            other => anyhow::bail!("unknown flag '{other}'"),
        }
    }
    Ok(opts)
}

#[derive(Serialize)]
struct RegistryFile {
    schema_version: u8,
    providers: Vec<RegistryProvider>,
}

#[derive(Serialize)]
struct RegistryProvider {
    id: String,
    display_name: Option<String>,
    api_docs: Option<String>,
    registration: &'static str,
    extraction_status: &'static str,
    disposition: &'static str,
}

fn find_duplicate_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut duplicates = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            duplicates.insert(id.to_string());
        }
    }
    duplicates.into_iter().collect()
}

fn expected_workflow_options_set(runnable: &BTreeSet<&str>) -> BTreeSet<String> {
    let mut expected: BTreeSet<String> = runnable.iter().map(|s| (*s).to_string()).collect();
    expected.insert("all".to_string());
    expected
}

fn check_workflow_options_items(
    items: &[serde_json::Value],
    expected_options: &BTreeSet<String>,
) -> std::result::Result<(), String> {
    let mut actual_options = BTreeSet::new();
    let mut duplicate_options = Vec::new();
    let mut non_string = false;
    for item in items {
        match item.as_str() {
            Some(s) => {
                if !actual_options.insert(s.to_string()) {
                    duplicate_options.push(s.to_string());
                }
            }
            None => non_string = true,
        }
    }
    if non_string {
        Err("provider options must all be strings".to_string())
    } else if !duplicate_options.is_empty() {
        Err(format!(
            "duplicate provider options: {}",
            duplicate_options.join(", ")
        ))
    } else if actual_options != *expected_options {
        let missing: Vec<_> = expected_options
            .difference(&actual_options)
            .cloned()
            .collect();
        let extra: Vec<_> = actual_options
            .difference(expected_options)
            .cloned()
            .collect();
        Err(format!(
            "workflow provider options mismatch: missing={missing:?}, extra={extra:?}; run: cargo run -p almanac-validator -- --write-workflow"
        ))
    } else {
        Ok(())
    }
}

fn plan_workflow_options_update(workflow_path: &Path, runnable: &BTreeSet<&str>) -> Result<String> {
    let raw = std::fs::read_to_string(workflow_path)
        .with_context(|| format!("reading {}", workflow_path.display()))?;
    let line_ending = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let has_trailing_newline = raw.ends_with('\n');

    let stripped_raw = if let Some(s) = raw.strip_suffix("\r\n") {
        s
    } else if let Some(s) = raw.strip_suffix('\n') {
        s
    } else {
        raw.as_str()
    };

    let lines: Vec<&str> = stripped_raw
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();

    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut options_line: Option<(usize, usize)> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed_start = line.trim_start_matches(' ');
        let indent = line.len() - trimmed_start.len();
        if trimmed_start.is_empty() || trimmed_start.starts_with('#') {
            continue;
        }
        if !trimmed_start.starts_with("- ")
            && let Some((raw_key, after_colon)) = trimmed_start.split_once(':')
            && (after_colon.is_empty()
                || after_colon.starts_with(' ')
                || after_colon.starts_with('#'))
        {
            let key = raw_key
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            while stack
                .last()
                .is_some_and(|(top_indent, _)| *top_indent >= indent)
            {
                stack.pop();
            }
            stack.push((indent, key));
            let path: Vec<&str> = stack.iter().map(|(_, k)| k.as_str()).collect();
            if path == ["on", "workflow_dispatch", "inputs", "provider", "options"] {
                options_line = Some((idx, indent));
                break;
            }
        }
    }

    let (opt_idx, opt_indent) = options_line.ok_or_else(|| {
        anyhow::anyhow!(
            "{}: could not locate on.workflow_dispatch.inputs.provider.options",
            workflow_path.display()
        )
    })?;

    let mut first_item_idx: Option<usize> = None;
    let mut last_item_idx: Option<usize> = None;
    let mut item_indent: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate().skip(opt_idx + 1) {
        let trimmed_start = line.trim_start_matches(' ');
        let indent = line.len() - trimmed_start.len();
        if trimmed_start.is_empty() || trimmed_start.starts_with('#') {
            continue;
        }
        if indent < opt_indent || (indent == opt_indent && !trimmed_start.starts_with("- ")) {
            break;
        }
        if trimmed_start.starts_with("- ") {
            if first_item_idx.is_none() {
                first_item_idx = Some(idx);
                item_indent = Some(indent);
            }
            last_item_idx = Some(idx);
        } else {
            break;
        }
    }

    let pad = " ".repeat(item_indent.unwrap_or(opt_indent + 2));
    let mut replacement_lines = Vec::with_capacity(runnable.len() + 1);
    replacement_lines.push(format!("{pad}- all"));
    for id in runnable {
        replacement_lines.push(format!("{pad}- {id}"));
    }

    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len() + replacement_lines.len());
    match (first_item_idx, last_item_idx) {
        (Some(start), Some(end)) => {
            out_lines.extend(lines[..start].iter().map(|s| (*s).to_string()));
            out_lines.extend(replacement_lines);
            out_lines.extend(lines[end + 1..].iter().map(|s| (*s).to_string()));
        }
        _ => {
            out_lines.extend(lines[..=opt_idx].iter().map(|s| (*s).to_string()));
            out_lines.extend(replacement_lines);
            out_lines.extend(lines[opt_idx + 1..].iter().map(|s| (*s).to_string()));
        }
    }

    let mut updated = out_lines.join(line_ending);
    if has_trailing_newline {
        updated.push_str(line_ending);
    }

    // Re-parse with serde_saphyr to guarantee structural validity before writing.
    let parsed = parse_yaml_str(&updated, &workflow_path.display().to_string())?;
    if !parsed["on"]["workflow_dispatch"].is_object() {
        anyhow::bail!(
            "{}: updated workflow missing on.workflow_dispatch",
            workflow_path.display()
        );
    }
    if parsed["permissions"]["contents"].as_str() != Some("read") {
        anyhow::bail!(
            "{}: updated workflow must preserve permissions.contents == \"read\"",
            workflow_path.display()
        );
    }
    let parsed_options = parsed["on"]["workflow_dispatch"]["inputs"]["provider"]["options"]
        .as_array()
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{}: updated workflow missing provider.options array",
                workflow_path.display()
            )
        })?;
    let expected_workflow_options = expected_workflow_options_set(runnable);
    check_workflow_options_items(parsed_options, &expected_workflow_options)
        .map_err(|msg| anyhow::anyhow!("{}: {msg}", workflow_path.display()))?;

    let mut expected_list = Vec::with_capacity(runnable.len() + 1);
    expected_list.push(serde_json::Value::String("all".to_string()));
    for id in runnable {
        expected_list.push(serde_json::Value::String((*id).to_string()));
    }
    if parsed_options != &expected_list {
        anyhow::bail!(
            "{}: updated workflow provider.options failed round-trip check",
            workflow_path.display()
        );
    }

    Ok(updated)
}

fn plan_registry_json(expected_registry: &RegistryFile, expected_count: usize) -> Result<String> {
    let formatted = format!("{}\n", serde_json::to_string_pretty(expected_registry)?);
    let parsed: serde_json::Value = serde_json::from_str(&formatted)
        .context("round-trip parsing planned scraper/providers.json")?;
    if parsed["schema_version"].as_u64() != Some(1) {
        anyhow::bail!("planned scraper/providers.json must have schema_version == 1");
    }
    let providers = parsed["providers"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("planned scraper/providers.json missing providers array"))?;
    if providers.len() != expected_count {
        anyhow::bail!(
            "planned scraper/providers.json provider count {} does not match expected {expected_count}",
            providers.len()
        );
    }
    let expected_value = serde_json::to_value(expected_registry)?;
    if parsed != expected_value {
        anyhow::bail!("planned scraper/providers.json failed round-trip equality check");
    }
    Ok(formatted)
}

fn validate_and_sync_registry(
    root: &Path,
    registry_inputs: &BTreeMap<String, RegistryProviderInput>,
    opts: &CliOptions,
    errors: &mut Vec<String>,
) -> Result<()> {
    println!("\nValidating scraper registry...");

    if (opts.write_workflow || opts.write_registry)
        && (!errors.is_empty() || registry_inputs.is_empty())
    {
        let reason = if !errors.is_empty() {
            "prior provider validation errors"
        } else {
            "no valid providers were loaded"
        };
        report_error(
            errors,
            format!("aborted registry/workflow writes due to {reason}"),
        );
        return Ok(());
    }

    let custom_dups = find_duplicate_ids(CUSTOM_PROVIDER_IDS.iter().copied());
    if !custom_dups.is_empty() {
        report_error(
            errors,
            format!(
                "duplicate custom dispatch registrations: {}",
                custom_dups.join(", ")
            ),
        );
    }

    let simple_dups = find_duplicate_ids(SIMPLE_PROVIDERS.iter().map(|&(id, _)| id));
    if !simple_dups.is_empty() {
        report_error(
            errors,
            format!(
                "duplicate generic dispatch registrations: {}",
                simple_dups.join(", ")
            ),
        );
    }

    let custom_set: BTreeSet<&str> = CUSTOM_PROVIDER_IDS.iter().copied().collect();
    let simple_set: BTreeSet<&str> = SIMPLE_PROVIDERS.iter().map(|&(id, _)| id).collect();
    let overlap: Vec<&str> = custom_set.intersection(&simple_set).copied().collect();
    if !overlap.is_empty() {
        report_error(
            errors,
            format!(
                "providers have duplicate dispatch registrations: {}",
                overlap.join(", ")
            ),
        );
    }

    let runnable_set: BTreeSet<&str> = custom_set.union(&simple_set).copied().collect();
    let unknown_dispatch: Vec<&str> = runnable_set
        .iter()
        .copied()
        .filter(|id| !registry_inputs.contains_key(*id))
        .collect();
    if !unknown_dispatch.is_empty() {
        report_error(
            errors,
            format!(
                "CLI dispatch references unknown providers: {}",
                unknown_dispatch.join(", ")
            ),
        );
    }

    if !custom_dups.is_empty()
        || !simple_dups.is_empty()
        || !overlap.is_empty()
        || !unknown_dispatch.is_empty()
    {
        return Ok(());
    }

    let expected_providers: Vec<RegistryProvider> = registry_inputs
        .iter()
        .map(|(id, meta)| {
            let registration = if custom_set.contains(id.as_str()) {
                "custom"
            } else if simple_set.contains(id.as_str()) {
                "generic"
            } else {
                "none"
            };
            let disposition = if registration != "none" {
                "registered_unverified"
            } else {
                "unregistered_unverified"
            };
            RegistryProvider {
                id: id.clone(),
                display_name: meta.display_name.clone(),
                api_docs: meta.api_docs.clone(),
                registration,
                extraction_status: "unverified",
                disposition,
            }
        })
        .collect();
    let expected_registry = RegistryFile {
        schema_version: 1,
        providers: expected_providers,
    };

    let workflow_path = root.join(".github/workflows/scraper.yml");
    let registry_path = root.join("scraper/providers.json");
    let expected_workflow_options = expected_workflow_options_set(&runnable_set);

    let planned_workflow = if opts.write_workflow {
        Some(plan_workflow_options_update(&workflow_path, &runnable_set)?)
    } else {
        None
    };

    let planned_registry = if opts.write_registry {
        Some(plan_registry_json(
            &expected_registry,
            registry_inputs.len(),
        )?)
    } else {
        None
    };

    if errors.is_empty() {
        if let Some(updated) = planned_workflow {
            std::fs::write(&workflow_path, updated)
                .with_context(|| format!("writing {}", workflow_path.display()))?;
            println!("  \u{2713} wrote .github/workflows/scraper.yml");
        }
        if let Some(formatted) = planned_registry {
            if let Some(parent) = registry_path.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            std::fs::write(&registry_path, formatted)
                .with_context(|| format!("writing {}", registry_path.display()))?;
            println!("  \u{2713} wrote scraper/providers.json");
        }
    }

    match load_yaml(&workflow_path) {
        Err(e) => report_error(errors, format!(".github/workflows/scraper.yml: {e}")),
        Ok(wf) => {
            let options_val = &wf["on"]["workflow_dispatch"]["inputs"]["provider"]["options"];
            match options_val.as_array() {
                None => report_error(
                    errors,
                    ".github/workflows/scraper.yml: missing on.workflow_dispatch.inputs.provider.options list".to_string(),
                ),
                Some(items) => match check_workflow_options_items(items, &expected_workflow_options) {
                    Err(msg) => {
                        report_error(errors, format!(".github/workflows/scraper.yml: {msg}"))
                    }
                    Ok(()) => println!("  \u{2713} .github/workflows/scraper.yml"),
                },
            }
        }
    }

    if !opts.write_registry {
        let expected_value = serde_json::to_value(&expected_registry)?;
        match std::fs::read_to_string(&registry_path) {
            Err(_) => report_error(
                errors,
                "scraper/providers.json is stale or missing; run: cargo run -p almanac-validator -- --write-registry".to_string(),
            ),
            Ok(raw) => match serde_json::from_str::<serde_json::Value>(&raw) {
                Err(e) => report_error(errors, format!("scraper/providers.json: invalid JSON: {e}")),
                Ok(actual_value) => {
                    if actual_value != expected_value {
                        report_error(
                            errors,
                            "scraper/providers.json is stale; run: cargo run -p almanac-validator -- --write-registry".to_string(),
                        );
                    } else {
                        println!("  \u{2713} scraper/providers.json");
                    }
                }
            },
        }
    }

    let unregistered_count = registry_inputs.len().saturating_sub(runnable_set.len());
    println!(
        "  Registry summary: {} providers, {} custom, {} generic, {} unregistered",
        registry_inputs.len(),
        custom_set.len(),
        simple_set.len(),
        unregistered_count
    );

    Ok(())
}

fn main() -> Result<()> {
    // Read-only subcommand; with no subcommand the catalog validation below is unchanged.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "catalog-diff") {
        return catalog_diff::run(&repo_root(), &args[1..]);
    }

    let opts = parse_cli_options()?;
    let registry_only = opts.check_registry || opts.write_registry || opts.write_workflow;

    let root = repo_root();
    let today = today_date_string();

    if registry_only {
        let provider_validator = load_schema(&root.join("schema/provider.schema.json"))?;
        let mut errors: Vec<String> = Vec::new();
        let mut source_index: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut provider_events: Vec<ValidationEvent> = Vec::new();

        println!("Validating providers...");
        let loaded_providers = load_and_validate_providers(
            &root,
            &provider_validator,
            &mut errors,
            &mut source_index,
            &mut provider_events,
        );
        print_events(&provider_events);

        validate_and_sync_registry(&root, &loaded_providers.registry_inputs, &opts, &mut errors)?;
        if opts.check_urls {
            run_url_checks(&source_index);
        }
        if errors.is_empty() {
            println!("Scraper registry valid");
            return Ok(());
        }
        println!("Found {} registry error(s)", errors.len());
        std::process::exit(1);
    }

    let details = validate_catalog_tree_detailed(
        &root,
        &CatalogValidationOptions {
            check_urls: opts.check_urls,
        },
    )?;

    println!("Validating providers...");
    print_events(&details.provider_events);

    println!("\nValidating models...");
    print_events(&details.model_events);

    println!("\nValidating aliases...");
    print_events(&details.alias_events);

    let mut errors = details.report.errors;
    let warnings = details.report.warnings;

    // --- Scraper registry ---
    validate_and_sync_registry(
        &root,
        &details.providers.registry_inputs,
        &opts,
        &mut errors,
    )?;

    // --- URL reachability (optional) ---
    if opts.check_urls {
        run_url_checks(&details.source_index);
    }

    // --- Summary ---
    let provider_count = details.report.provider_count;
    let file_total =
        provider_count + details.model_values.len() + usize::from(details.aliases_exists);

    print_catalog_summary(
        &details.model_values,
        provider_count,
        details.report.alias_count,
        &today,
    );

    if errors.is_empty() {
        if !warnings.is_empty() {
            println!("Found {} warning(s) (non-fatal)", warnings.len());
        }
        println!("All {file_total} file(s) valid");
        Ok(())
    } else {
        println!(
            "Found {} error(s) across {file_total} file(s)",
            errors.len()
        );
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use almanac_scraper::catalog_validate::{
        ModelMeta, ProviderMeta, duplicate_alias_keys, optional_string, string_array,
        validate_alias_target_status, validate_date_order, validate_lifecycle_replacement,
        validate_no_parameter_overlap, validate_official_confidence_sources, validate_url,
    };
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn schema_accepts_explicit_unknown_candidate_and_rejects_inconsistent_state() {
        let validator = load_schema(&repo_root().join("schema/model.schema.json")).unwrap();
        let candidate: serde_json::Value = parse_yaml_str(
            r#"
id: candidate
provider: example
display_name: Candidate
status: unknown
context_window: null
context_window_state: unknown
max_output_tokens: null
max_output_tokens_state: unknown
modalities: null
modalities_state: unknown
capabilities: {}
capabilities_state: unknown
parameters:
  supported: []
  rejected: []
  deprecated_for_this_model: []
parameters_state: unknown
pricing: null
pricing_state: unknown
last_verified: null
confidence: unknown
endpoint_family: unknown
sources:
  - url: https://example.com/models
"#,
            "candidate.yaml",
        )
        .unwrap();

        let validation_errors: Vec<_> = validator.iter_errors(&candidate).collect();
        assert!(
            validation_errors.is_empty(),
            "candidate validation errors: {validation_errors:?}"
        );
        let mut unknown_with_parameters = candidate.clone();
        unknown_with_parameters["parameters"]["supported"] = serde_json::json!(["tools"]);
        assert!(!validator.is_valid(&unknown_with_parameters));
        let mut inapplicable_with_parameters = candidate.clone();
        inapplicable_with_parameters["parameters_state"] = serde_json::json!("not_applicable");
        inapplicable_with_parameters["parameters"]["rejected"] = serde_json::json!(["tools"]);
        assert!(!validator.is_valid(&inapplicable_with_parameters));
        let mut inconsistent = candidate;
        inconsistent["context_window_state"] = serde_json::json!("known");
        assert!(!validator.is_valid(&inconsistent));

        let mut missing_published_price: serde_json::Value = parse_yaml_str(
            r#"
id: candidate
provider: example
display_name: Candidate
status: unknown
context_window: null
context_window_state: unknown
max_output_tokens: null
max_output_tokens_state: unknown
modalities: null
modalities_state: unknown
capabilities: {}
capabilities_state: unknown
parameters:
  supported: []
  rejected: []
  deprecated_for_this_model: []
parameters_state: unknown
pricing: null
pricing_state: published
last_verified: null
confidence: unknown
endpoint_family: unknown
sources:
  - url: https://example.com/models
"#,
            "missing_published_price.yaml",
        )
        .unwrap();
        assert!(!validator.is_valid(&missing_published_price));
        missing_published_price["pricing_state"] = serde_json::json!("unknown");
        missing_published_price["pricing"] = serde_json::json!({
            "currency": "USD",
            "input": 1.0,
            "output": 2.0
        });
        assert!(!validator.is_valid(&missing_published_price));
        missing_published_price["pricing_state"] = serde_json::json!("free");
        assert!(!validator.is_valid(&missing_published_price));
    }

    fn meta_with_parameters(
        supported: Vec<&str>,
        rejected: Vec<&str>,
        deprecated: Vec<&str>,
    ) -> ModelMeta {
        ModelMeta {
            path: PathBuf::from("models/test/test-model.yaml"),
            status: "active".to_string(),
            replacement: None,
            release_date: None,
            deprecation_date: None,
            sunset_date: None,
            parameters_supported: supported.into_iter().map(str::to_string).collect(),
            parameters_rejected: rejected.into_iter().map(str::to_string).collect(),
            parameters_deprecated: deprecated.into_iter().map(str::to_string).collect(),
        }
    }

    #[test]
    fn optional_string_ignores_null_and_empty_values() {
        let data = json!({
            "missing_date": null,
            "empty_replacement": "",
            "replacement": "gpt-4o"
        });

        assert_eq!(optional_string(&data, "missing_date"), None);
        assert_eq!(optional_string(&data, "empty_replacement"), None);
        assert_eq!(
            optional_string(&data, "replacement"),
            Some("gpt-4o".to_string())
        );
    }

    #[test]
    fn string_array_reads_nested_string_arrays() {
        let data = json!({
            "parameters": {
                "supported": ["temperature", "top_p"]
            }
        });

        assert_eq!(
            string_array(&data, &["parameters", "supported"]),
            vec!["temperature".to_string(), "top_p".to_string()]
        );
        assert!(string_array(&data, &["parameters", "rejected"]).is_empty());
    }

    #[test]
    fn date_order_validation_reports_later_left_date() {
        let mut errors = Vec::new();

        validate_date_order(
            &mut errors,
            "models/test/test-model.yaml",
            "release_date",
            &Some("2025-01-02".to_string()),
            "deprecation_date",
            &Some("2025-01-01".to_string()),
        );

        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains(
            "release_date '2025-01-02' must be on or before deprecation_date '2025-01-01'"
        ));
    }

    #[test]
    fn parameter_overlap_validation_reports_conflicting_arrays() {
        let mut errors = Vec::new();
        let meta = meta_with_parameters(
            vec!["temperature", "top_p"],
            vec!["temperature"],
            vec!["top_p"],
        );

        validate_no_parameter_overlap(&mut errors, "models/test/test-model.yaml", &meta);

        assert_eq!(errors.len(), 2);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("temperature") && e.contains("supported and rejected"))
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("top_p") && e.contains("supported and deprecated"))
        );
    }

    #[test]
    fn url_validation_requires_http_url() {
        let mut errors = Vec::new();

        validate_url(
            &mut errors,
            "providers/test.yaml",
            "website",
            Some("example.com"),
        );
        validate_url(
            &mut errors,
            "providers/test.yaml",
            "api_docs",
            Some("https://example.com/docs"),
        );

        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("must be an http(s) URL"));
    }

    #[test]
    fn openai_official_confidence_requires_openai_source() {
        let mut errors = Vec::new();
        let data = json!({
            "provider": "openai",
            "confidence": "official",
            "sources": [
                {"url": "https://example.com/models/gpt-test", "last_verified": "2026-05-12"}
            ]
        });
        let providers = HashMap::from([(
            "openai".to_string(),
            ProviderMeta {
                website: Some("https://openai.com".to_string()),
                api_docs: Some("https://platform.openai.com/docs".to_string()),
            },
        )]);

        validate_official_confidence_sources(
            &mut errors,
            "models/openai/gpt-test.yaml",
            &data,
            &providers,
        );

        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("official openai model must cite an official provider source"));
    }

    #[test]
    fn openai_official_confidence_accepts_openai_source() {
        let mut errors = Vec::new();
        let data = json!({
            "provider": "openai",
            "confidence": "official",
            "sources": [
                {"url": "https://developers.openai.com/api/docs/models/gpt-test", "last_verified": "2026-05-12"}
            ]
        });
        let providers = HashMap::from([(
            "openai".to_string(),
            ProviderMeta {
                website: Some("https://openai.com".to_string()),
                api_docs: Some("https://platform.openai.com/docs".to_string()),
            },
        )]);

        validate_official_confidence_sources(
            &mut errors,
            "models/openai/gpt-test.yaml",
            &data,
            &providers,
        );

        assert!(errors.is_empty());
    }

    #[test]
    fn official_confidence_accepts_provider_api_docs_domain() {
        let mut errors = Vec::new();
        let data = json!({
            "provider": "anthropic",
            "confidence": "official",
            "sources": [
                {"url": "https://docs.anthropic.com/en/docs/about-claude/models", "last_verified": "2026-05-12"}
            ]
        });
        let providers = HashMap::from([(
            "anthropic".to_string(),
            ProviderMeta {
                website: Some("https://www.anthropic.com".to_string()),
                api_docs: Some("https://docs.anthropic.com".to_string()),
            },
        )]);

        validate_official_confidence_sources(
            &mut errors,
            "models/anthropic/claude-test.yaml",
            &data,
            &providers,
        );

        assert!(errors.is_empty());
    }

    #[test]
    fn official_confidence_accepts_alibaba_china_portal() {
        // help.aliyun.com (aliyun.com) is Alibaba's first-party China portal,
        // distinct from the alibabacloud.com international domain.
        let mut errors = Vec::new();
        let data = json!({
            "provider": "alibaba",
            "confidence": "official",
            "sources": [
                {"url": "https://help.aliyun.com/zh/model-studio/billing-for-model-studio", "last_verified": "2026-06-14"}
            ]
        });
        let providers = HashMap::from([(
            "alibaba".to_string(),
            ProviderMeta {
                website: Some("https://www.alibabacloud.com/product/modelstudio".to_string()),
                api_docs: Some("https://www.alibabacloud.com/help/en/model-studio/".to_string()),
            },
        )]);

        validate_official_confidence_sources(
            &mut errors,
            "models/alibaba/qwen3.7-plus.yaml",
            &data,
            &providers,
        );

        assert!(errors.is_empty());
    }

    #[test]
    fn official_confidence_accepts_bytedance_byteplus_portal() {
        // docs.byteplus.com (byteplus.com) is ByteDance's international AI
        // platform, distinct from the volcengine.com China domain.
        let mut errors = Vec::new();
        let data = json!({
            "provider": "bytedance",
            "confidence": "official",
            "sources": [
                {"url": "https://docs.byteplus.com/en/docs/ModelArk/1544106", "last_verified": "2026-06-14"}
            ]
        });
        let providers = HashMap::from([(
            "bytedance".to_string(),
            ProviderMeta {
                website: Some("https://www.volcengine.com".to_string()),
                api_docs: Some("https://www.volcengine.com/docs/82379/1174490".to_string()),
            },
        )]);

        validate_official_confidence_sources(
            &mut errors,
            "models/bytedance/seed-2.0-code.yaml",
            &data,
            &providers,
        );

        assert!(errors.is_empty());
    }

    #[test]
    fn duplicate_alias_keys_detects_duplicate_yaml_entries() {
        let raw = r#"
aliases:
  gpt-latest: gpt-4o
  claude-latest: claude-sonnet-4-6
  gpt-latest: gpt-5
"#;

        assert_eq!(duplicate_alias_keys(raw), vec!["gpt-latest".to_string()]);
    }

    #[test]
    fn lifecycle_replacement_validation_requires_successor_for_inactive_models() {
        let mut errors = Vec::new();
        let model_ids = HashMap::new();
        let mut meta = meta_with_parameters(vec![], vec![], vec![]);
        meta.status = "deprecated".to_string();

        validate_lifecycle_replacement(
            &mut errors,
            "models/test/test-model.yaml",
            &meta,
            &model_ids,
        );

        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("deprecated model must define replacement"));
    }

    #[test]
    fn latest_alias_requires_active_target() {
        let mut errors = Vec::new();
        let mut meta = meta_with_parameters(vec![], vec![], vec![]);
        meta.status = "deprecated".to_string();

        validate_alias_target_status(&mut errors, "test-latest", "test-old", &meta);

        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("latest alias must point to an active model"));
    }

    #[test]
    fn non_latest_alias_allows_deprecated_target() {
        let mut errors = Vec::new();
        let mut meta = meta_with_parameters(vec![], vec![], vec![]);
        meta.status = "deprecated".to_string();

        validate_alias_target_status(&mut errors, "test-old", "test-old", &meta);

        assert!(errors.is_empty());
    }

    #[test]
    fn freshness_stats_count_stale_and_missing_pricing_models() {
        let models = vec![
            json!({
                "id": "fresh-priced",
                "last_verified": "2026-05-01",
                "pricing": {"currency": "USD", "input": 1.0, "output": 2.0}
            }),
            json!({
                "id": "stale-unpriced",
                "last_verified": "2025-12-31"
            }),
            json!({
                "id": "missing-date",
                "pricing": {"currency": "USD", "input": 1.0, "output": 2.0}
            }),
        ];

        let stats = freshness_stats(&models, "2026-05-03", 90);

        assert_eq!(stats.total_models, 3);
        assert_eq!(stats.stale_models, 1);
        assert_eq!(stats.missing_pricing, 1);
        assert_eq!(stats.missing_last_verified, 1);
    }
}

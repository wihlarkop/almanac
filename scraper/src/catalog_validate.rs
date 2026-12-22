use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Serialize;
use walkdir::WalkDir;

use crate::staging_fs::reject_symlink_or_reparse_meta;

const EMBEDDED_PROVIDER_SCHEMA: &str = include_str!("../../schema/provider.schema.json");
const EMBEDDED_MODEL_SCHEMA: &str = include_str!("../../schema/model.schema.json");

#[derive(Debug, Clone, Copy, Default)]
pub struct CatalogValidationOptions {
    /// Reserved for CLI URL reachability checks (`validator` runs network checks separately).
    pub check_urls: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CatalogValidationReport {
    pub valid: bool,
    pub provider_count: usize,
    pub model_count: usize,
    pub alias_count: usize,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationEvent {
    Ok(String),
    Error(String),
    Warning(String),
}

#[derive(Debug, Clone)]
pub struct ModelMeta {
    pub path: PathBuf,
    pub status: String,
    pub replacement: Option<String>,
    pub release_date: Option<String>,
    pub deprecation_date: Option<String>,
    pub sunset_date: Option<String>,
    pub parameters_supported: Vec<String>,
    pub parameters_rejected: Vec<String>,
    pub parameters_deprecated: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProviderMeta {
    pub website: Option<String>,
    pub api_docs: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RegistryProviderInput {
    pub display_name: Option<String>,
    pub api_docs: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LoadedProviders {
    pub ids: HashSet<String>,
    pub meta: HashMap<String, ProviderMeta>,
    pub registry_inputs: BTreeMap<String, RegistryProviderInput>,
}

#[derive(Debug, Clone)]
pub struct CatalogValidationDetails {
    pub report: CatalogValidationReport,
    pub providers: LoadedProviders,
    pub model_values: Vec<serde_json::Value>,
    pub source_index: BTreeMap<String, Vec<String>>,
    pub aliases_exists: bool,
    pub provider_events: Vec<ValidationEvent>,
    pub model_events: Vec<ValidationEvent>,
    pub alias_events: Vec<ValidationEvent>,
}

pub fn load_schema(path: &Path) -> Result<jsonschema::Validator> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("reading schema {}", path.display()))?;
    let schema: serde_json::Value =
        serde_json::from_str(&raw).with_context(|| format!("parsing schema {}", path.display()))?;
    jsonschema::validator_for(&schema)
        .with_context(|| format!("compiling schema {}", path.display()))
}

fn load_schema_or_embedded(
    root: &Path,
    rel_path: &str,
    embedded: &str,
) -> Result<jsonschema::Validator> {
    let path = root.join(rel_path);
    if path.exists() {
        return load_schema(&path);
    }
    let schema: serde_json::Value =
        serde_json::from_str(embedded).with_context(|| format!("parsing embedded {rel_path}"))?;
    jsonschema::validator_for(&schema).with_context(|| format!("compiling embedded {rel_path}"))
}

pub fn parse_yaml_str(raw: &str, label: &str) -> Result<serde_json::Value> {
    let opts = serde_saphyr::options! {
        strict_booleans: true,
    };
    serde_saphyr::from_str_with_options(raw, opts).with_context(|| format!("parsing YAML {label}"))
}

pub fn load_yaml(path: &Path) -> Result<serde_json::Value> {
    let raw =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse_yaml_str(&raw, &path.display().to_string())
}

/// Lists the records of one catalog directory in path order.
///
/// Anything that could hide a record is reported as an error instead of being skipped: a missing or
/// empty directory, traversal failures, links, special files, and YAML files outside `layout`. The
/// server applies the same rules when it loads a catalog (`server/src/state.rs`).
fn catalog_yaml_files(
    root: &Path,
    name: &str,
    layout: &str,
    record_depth: usize,
    errors: &mut Vec<String>,
    events: &mut Vec<ValidationEvent>,
) -> Vec<PathBuf> {
    let dir = root.join(name);
    match inspect_catalog_path(&dir) {
        Ok(Some(meta)) if meta.is_dir() => {}
        Ok(Some(_)) => {
            push_error(errors, events, format!("{name}: must be a directory"));
            return vec![];
        }
        Ok(None) => {
            push_error(
                errors,
                events,
                format!("{name}: required catalog directory does not exist"),
            );
            return vec![];
        }
        Err(e) => {
            push_error(errors, events, format!("{name}: {e:#}"));
            return vec![];
        }
    }

    let mut paths = Vec::new();
    for entry in WalkDir::new(&dir).min_depth(1) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                push_error(errors, events, format!("{name}: listing failed: {e}"));
                continue;
            }
        };
        let path = entry.path();
        let rel = rel_path(root, path);
        let meta = match inspect_catalog_path(path) {
            Ok(Some(meta)) => meta,
            Ok(None) => {
                push_error(errors, events, format!("{rel}: disappeared while listing"));
                continue;
            }
            Err(e) => {
                push_error(errors, events, format!("{rel}: {e:#}"));
                continue;
            }
        };
        // Includes `.yml` and upper-case variants, which would otherwise be skipped without notice.
        let file_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !file_name.ends_with(".yaml") && !file_name.ends_with(".yml") {
            continue;
        }
        if !meta.is_file()
            || entry.depth() != record_depth
            || path.extension().is_none_or(|x| x != "yaml")
        {
            push_error(
                errors,
                events,
                format!("{rel}: misplaced catalog record, expected a file at {layout}"),
            );
            continue;
        }
        paths.push(path.to_path_buf());
    }
    if paths.is_empty() {
        push_error(
            errors,
            events,
            format!("{name}: required catalog directory contains no .yaml files"),
        );
    }
    paths.sort();
    paths
}

/// Metadata of a catalog path without following links, or `None` when it does not exist. Links,
/// Windows reparse points and special files are errors.
fn inspect_catalog_path(path: &Path) -> Result<Option<std::fs::Metadata>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("inspecting {}", path.display())),
    };
    reject_symlink_or_reparse_meta(path, &meta)?;
    anyhow::ensure!(
        meta.is_dir() || meta.is_file(),
        "not a regular file or directory"
    );
    Ok(Some(meta))
}

fn stem(path: &Path) -> &str {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}

pub fn optional_string(data: &serde_json::Value, key: &str) -> Option<String> {
    data[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

pub fn string_array(data: &serde_json::Value, path: &[&str]) -> Vec<String> {
    let mut current = data;
    for key in path {
        current = &current[*key];
    }
    current
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn push_error(errors: &mut Vec<String>, events: &mut Vec<ValidationEvent>, message: String) {
    events.push(ValidationEvent::Error(message.clone()));
    errors.push(message);
}

pub(crate) fn is_http_url(value: &str) -> bool {
    let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    else {
        return false;
    };

    rest.contains('.') && !rest.contains(char::is_whitespace)
}

pub(crate) fn is_valid_ymd(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let Ok(month) = value[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = value[8..10].parse::<u32>() else {
        return false;
    };
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

pub fn validate_url(errors: &mut Vec<String>, rel: &str, field: &str, value: Option<&str>) {
    let Some(value) = value else {
        return;
    };

    if !is_http_url(value) {
        errors.push(format!("{rel}: {field} '{value}' must be an http(s) URL"));
    }
}

fn validate_sources(errors: &mut Vec<String>, rel: &str, data: &serde_json::Value) {
    if let Some(sources) = data["sources"].as_array() {
        for (index, source) in sources.iter().enumerate() {
            validate_url(
                errors,
                rel,
                &format!("sources[{index}].url"),
                source["url"].as_str(),
            );
        }
    }

    if let Some(sources) = data["decision_api"]["sources"].as_array() {
        for (index, source) in sources.iter().enumerate() {
            validate_url(
                errors,
                rel,
                &format!("decision_api.sources[{index}].url"),
                source["url"].as_str(),
            );
        }
    }

    if let Some(sources) = data["replacement_absence"]["sources"].as_array() {
        for (index, source) in sources.iter().enumerate() {
            validate_url(
                errors,
                rel,
                &format!("replacement_absence.sources[{index}].url"),
                source["url"].as_str(),
            );
        }
    }
}

fn url_host(url: &str) -> Option<String> {
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?
        .split('/')
        .next()?
        .split(':')
        .next()?
        .trim()
        .trim_start_matches("www.");

    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn registrable_domain(host: &str) -> Option<String> {
    let parts: Vec<_> = host.split('.').filter(|part| !part.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }

    Some(format!(
        "{}.{}",
        parts[parts.len() - 2],
        parts[parts.len() - 1]
    ))
}

fn official_source_roots(provider: &str, providers: &HashMap<String, ProviderMeta>) -> Vec<String> {
    let mut roots = Vec::new();

    if let Some(meta) = providers.get(provider) {
        for url in [&meta.website, &meta.api_docs].into_iter().flatten() {
            if let Some(host) = url_host(url)
                && let Some(root) = registrable_domain(&host)
            {
                roots.push(root);
            }
        }
    }

    // Some providers publish authoritative docs/pricing on more than one
    // first-party domain (e.g. a regional or international portal). These are
    // all owned by the provider and count as official sources.
    match provider {
        "anthropic" => roots.push("claude.com".to_string()),
        "google" => roots.push("google.com".to_string()),
        // Alibaba's China portal (Model Studio / Bailian docs + pricing).
        "alibaba" => roots.push("aliyun.com".to_string()),
        // ByteDance's international AI platform (BytePlus ModelArk).
        "bytedance" => roots.push("byteplus.com".to_string()),
        _ => {}
    }

    roots.sort();
    roots.dedup();
    roots
}

fn is_official_provider_url(url: &str, allowed_roots: &[String]) -> bool {
    url_host(url)
        .and_then(|host| registrable_domain(&host))
        .is_some_and(|root| allowed_roots.iter().any(|allowed| allowed == &root))
}

pub fn validate_official_confidence_sources(
    errors: &mut Vec<String>,
    rel: &str,
    data: &serde_json::Value,
    providers: &HashMap<String, ProviderMeta>,
) {
    if data["confidence"].as_str() != Some("official") {
        return;
    }

    let provider = data["provider"].as_str().unwrap_or_default();
    let allowed_roots = official_source_roots(provider, providers);
    if allowed_roots.is_empty() {
        return;
    }

    let has_official_source = data["sources"]
        .as_array()
        .map(|sources| {
            sources
                .iter()
                .filter_map(|source| source["url"].as_str())
                .any(|url| is_official_provider_url(url, &allowed_roots))
        })
        .unwrap_or(false)
        || data["decision_api"]["sources"]
            .as_array()
            .map(|sources| {
                sources
                    .iter()
                    .filter_map(|source| source["url"].as_str())
                    .any(|url| is_official_provider_url(url, &allowed_roots))
            })
            .unwrap_or(false);

    if !has_official_source {
        errors.push(format!(
            "{rel}: official {provider} model must cite an official provider source ({})",
            allowed_roots.join(", ")
        ));
    }
}

pub fn validate_lifecycle_replacement(
    errors: &mut Vec<String>,
    rel: &str,
    meta: &ModelMeta,
    model_ids: &HashMap<String, String>,
) {
    if let Some(replacement) = &meta.replacement {
        if !model_ids.contains_key(replacement) {
            errors.push(format!(
                "{rel}: replacement '{replacement}' does not match any model id"
            ));
        }
        return;
    }

    if matches!(
        meta.status.as_str(),
        "deprecating" | "deprecated" | "retired"
    ) {
        errors.push(format!(
            "{rel}: {} model must define replacement model id",
            meta.status
        ));
    }
}

pub fn validate_alias_target_status(
    errors: &mut Vec<String>,
    alias: &str,
    target: &str,
    meta: &ModelMeta,
) {
    if alias.ends_with("-latest") && meta.status != "active" {
        errors.push(format!(
            "aliases.yaml: '{alias}' -> '{target}' latest alias must point to an active model, found {}",
            meta.status
        ));
    }
}

pub fn duplicate_alias_keys(raw: &str) -> Vec<String> {
    let mut in_aliases = false;
    let mut seen = HashSet::new();
    let mut duplicates = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if trimmed == "aliases:" {
            in_aliases = true;
            continue;
        }

        if in_aliases && !line.starts_with(' ') && !line.starts_with('\t') {
            break;
        }

        if !in_aliases {
            continue;
        }

        let Some((key, _)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_matches('"').trim_matches('\'').to_string();
        if !seen.insert(key.clone()) {
            duplicates.push(key);
        }
    }

    duplicates.sort();
    duplicates.dedup();
    duplicates
}

pub fn validate_date_order(
    errors: &mut Vec<String>,
    rel: &str,
    left_name: &str,
    left: &Option<String>,
    right_name: &str,
    right: &Option<String>,
) {
    if let (Some(left), Some(right)) = (left, right)
        && left > right
    {
        errors.push(format!(
            "{rel}: {left_name} '{left}' must be on or before {right_name} '{right}'"
        ));
    }
}

pub fn validate_no_parameter_overlap(errors: &mut Vec<String>, rel: &str, meta: &ModelMeta) {
    let supported: HashSet<_> = meta.parameters_supported.iter().collect();
    let rejected: HashSet<_> = meta.parameters_rejected.iter().collect();
    let deprecated: HashSet<_> = meta.parameters_deprecated.iter().collect();

    for param in supported.intersection(&rejected) {
        errors.push(format!(
            "{rel}: parameter '{param}' cannot be both supported and rejected"
        ));
    }

    for param in supported.intersection(&deprecated) {
        errors.push(format!(
            "{rel}: parameter '{param}' cannot be both supported and deprecated for this model"
        ));
    }

    for param in rejected.intersection(&deprecated) {
        errors.push(format!(
            "{rel}: parameter '{param}' cannot be both rejected and deprecated for this model"
        ));
    }
}

pub fn validate_decision_api(errors: &mut Vec<String>, rel: &str, data: &serde_json::Value) {
    let endpoint_family = data["endpoint_family"].as_str().unwrap_or("unknown");
    let supported_has_decisions = data["supported_endpoint_families"]
        .as_array()
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("decisions")));

    if let Some(decision_obj) = data["decision_api"].as_object() {
        let native = decision_obj
            .get("native")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !native && (endpoint_family == "decisions" || supported_has_decisions) {
            errors.push(format!(
                "{rel}: decision_api.native is false, so endpoint_family and supported_endpoint_families cannot include 'decisions'"
            ));
        } else if native && endpoint_family != "decisions" && !supported_has_decisions {
            errors.push(format!(
                "{rel}: decision_api.native is true, so endpoint_family or supported_endpoint_families must include 'decisions'"
            ));
        }
    } else if endpoint_family == "decisions" || supported_has_decisions {
        errors.push(format!(
            "{rel}: models supporting 'decisions' endpoint_family must define decision_api with native: true"
        ));
    }
}

#[derive(Debug, Clone)]
struct ReplacementAbsenceMeta {
    reason_code: String,
    summary: String,
}

fn validate_replacement_absence(
    errors: &mut Vec<String>,
    rel: &str,
    data: &serde_json::Value,
) -> Option<ReplacementAbsenceMeta> {
    let absence = data["replacement_absence"].as_object()?;
    let status = data["status"].as_str().unwrap_or_default();
    if !matches!(status, "deprecating" | "deprecated" | "retired")
        || optional_string(data, "replacement").is_some()
    {
        errors.push(format!(
            "{rel}: replacement_absence is only allowed on deprecating, deprecated, or retired models with replacement: null"
        ));
        return None;
    }

    let reason_code = absence
        .get("reason_code")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let summary = absence
        .get("summary")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    if matches!(
        reason_code.as_str(),
        "provider_discontinued" | "no_direct_successor"
    ) && status != "retired"
    {
        errors.push(format!(
            "{rel}: replacement_absence reason '{reason_code}' is only valid for retired models"
        ));
        return None;
    }

    Some(ReplacementAbsenceMeta {
        reason_code,
        summary,
    })
}

pub fn validate_pricing_offers(errors: &mut Vec<String>, rel: &str, data: &serde_json::Value) {
    let model_pricing_state = data["pricing_state"].as_str();
    let legacy_pricing_present = data["pricing"].as_object().is_some();

    if model_pricing_state == Some("free")
        && let Some(pricing) = data["pricing"].as_object()
    {
        for (key, value) in pricing {
            if let Some(num) = value.as_f64()
                && num > 0.0
            {
                errors.push(format!(
                    "{rel}: pricing_state is 'free' but pricing.{key} is positive ({num})"
                ));
            }
        }
        if let Some(tiers) = pricing.get("tiers").and_then(|v| v.as_array()) {
            for (tier_idx, tier) in tiers.iter().enumerate() {
                if let Some(tier_obj) = tier.as_object() {
                    for key in ["input", "output", "cached_input"] {
                        if let Some(num) = tier_obj.get(key).and_then(|v| v.as_f64())
                            && num > 0.0
                        {
                            errors.push(format!(
                                "{rel}: pricing_state is 'free' but pricing.tiers[{tier_idx}].{key} is positive ({num})"
                            ));
                        }
                    }
                }
            }
        }
    }

    if data["pricing_offers"].is_null() {
        if model_pricing_state == Some("published") && !legacy_pricing_present {
            errors.push(format!(
                "{rel}: pricing_state is 'published' without legacy pricing object, so pricing_offers must contain at least one 'published' component"
            ));
        }
        return;
    }

    let Some(offers) = data["pricing_offers"].as_array() else {
        errors.push(format!("{rel}: pricing_offers must be an array or null"));
        return;
    };

    if offers.is_empty() {
        if model_pricing_state == Some("published") && !legacy_pricing_present {
            errors.push(format!(
                "{rel}: pricing_state is 'published' without legacy pricing object, so pricing_offers must contain at least one 'published' component"
            ));
        } else if model_pricing_state == Some("free") && !legacy_pricing_present {
            errors.push(format!(
                "{rel}: pricing_state is 'free' without legacy pricing object, so pricing_offers must contain at least one unconditional 'free' component"
            ));
        }
        return;
    }

    type TierKey = (String, String, String, BTreeMap<String, String>);
    type TierEntry = (usize, Option<u64>, Option<u64>);

    let mut has_published_component = false;
    let mut has_unconditional_free_component = false;

    for (offer_idx, offer) in offers.iter().enumerate() {
        if let Err(err) = crate::catalog::validate_schema_pricing_offer_value(offer) {
            errors.push(format!("{rel}: pricing_offers[{offer_idx}] {err}"));
        }

        let Some(components) = offer["components"].as_array() else {
            continue;
        };

        let mut tier_groups: BTreeMap<TierKey, Vec<TierEntry>> = BTreeMap::new();

        for (comp_idx, comp) in components.iter().enumerate() {
            let comp_prefix = format!("{rel}: pricing_offers[{offer_idx}].components[{comp_idx}]");
            let state = comp["state"].as_str().unwrap_or_default();
            if state == "published" {
                has_published_component = true;
            }

            match model_pricing_state {
                Some("free") => {
                    if !matches!(state, "free" | "not_applicable") {
                        errors.push(format!(
                            "{comp_prefix} cannot have state '{state}' when pricing_state is 'free'"
                        ));
                    }
                    if let Some(rate_str) = comp["rate"].as_str()
                        && crate::pricing_contract::ExactDecimal::parse(rate_str)
                            .is_ok_and(|dec| !dec.is_zero())
                    {
                        errors.push(format!(
                            "{comp_prefix} cannot have positive rate '{rate_str}' when pricing_state is 'free'"
                        ));
                    }
                    if state == "free" && !component_value_is_unconditional_free(comp) {
                        errors.push(format!(
                            "{comp_prefix} cannot have component-level restrictions (prompt bounds, qualifiers, or credit_issuer) when pricing_state is 'free'"
                        ));
                    }
                }
                Some("not_applicable") => {
                    if matches!(state, "published" | "free") {
                        errors.push(format!(
                            "{comp_prefix} cannot have state '{state}' when pricing_state is 'not_applicable'"
                        ));
                    }
                }
                Some(ms @ ("unknown" | "not_published")) if state == "published" => {
                    errors.push(format!(
                        "{comp_prefix} cannot have state 'published' when pricing_state is '{ms}'"
                    ));
                }
                _ => {}
            }

            let min_tokens = comp["prompt_min_tokens"].as_u64();
            let max_tokens = comp["prompt_max_tokens"].as_u64();

            if min_tokens.is_some() || max_tokens.is_some() {
                let meter = comp["meter"].as_str().unwrap_or_default().to_string();
                let direction = comp["direction"].as_str().unwrap_or_default().to_string();
                let modality = comp["modality"].as_str().unwrap_or_default().to_string();
                let qualifiers: BTreeMap<String, String> = comp["qualifiers"]
                    .as_object()
                    .map(|obj| {
                        obj.iter()
                            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                tier_groups
                    .entry((meter, direction, modality, qualifiers))
                    .or_default()
                    .push((comp_idx, min_tokens, max_tokens));
            }
        }

        if model_pricing_state == Some("free")
            && components
                .iter()
                .any(|comp| comp["state"].as_str() == Some("free"))
        {
            let has_scope_restrictions = offer_value_has_commercial_scope_restrictions(offer);
            if has_scope_restrictions {
                errors.push(format!(
                    "{rel}: pricing_offers[{offer_idx}] cannot have commercial scope restrictions when pricing_state is 'free'"
                ));
            }

            let has_primary_free = components.iter().any(|comp| {
                comp["state"].as_str() == Some("free")
                    && matches!(
                        comp["direction"].as_str(),
                        Some("input" | "output" | "operation" | "request" | "credit")
                    )
            });
            if !has_primary_free {
                errors.push(format!(
                    "{rel}: pricing_offers[{offer_idx}] must include at least one primary-usage 'free' component when pricing_state is 'free'"
                ));
            }

            let is_token = |comp: &serde_json::Value| -> bool {
                comp["meter"].as_str().is_some_and(is_token_meter_str)
            };
            let has_token_input_free = components.iter().any(|comp| {
                is_token(comp)
                    && comp["direction"].as_str() == Some("input")
                    && comp["state"].as_str() == Some("free")
            });
            let has_token_input_na = components.iter().any(|comp| {
                is_token(comp)
                    && comp["direction"].as_str() == Some("input")
                    && comp["state"].as_str() == Some("not_applicable")
            });
            let has_token_output_free = components.iter().any(|comp| {
                is_token(comp)
                    && comp["direction"].as_str() == Some("output")
                    && comp["state"].as_str() == Some("free")
            });
            let has_token_output_na = components.iter().any(|comp| {
                is_token(comp)
                    && comp["direction"].as_str() == Some("output")
                    && comp["state"].as_str() == Some("not_applicable")
            });

            let missing_paired_output =
                has_token_input_free && !(has_token_output_free || has_token_output_na);
            if missing_paired_output {
                errors.push(format!(
                    "{rel}: pricing_offers[{offer_idx}] has free token input without free or not_applicable token output when pricing_state is 'free'"
                ));
            }
            let missing_paired_input =
                has_token_output_free && !(has_token_input_free || has_token_input_na);
            if missing_paired_input {
                errors.push(format!(
                    "{rel}: pricing_offers[{offer_idx}] has free token output without free or not_applicable token input when pricing_state is 'free'"
                ));
            }

            let all_free_comps_unconditional = components
                .iter()
                .filter(|comp| comp["state"].as_str() == Some("free"))
                .all(component_value_is_unconditional_free);
            if !has_scope_restrictions
                && all_free_comps_unconditional
                && has_primary_free
                && !missing_paired_output
                && !missing_paired_input
            {
                has_unconditional_free_component = true;
            }
        }

        for bounds in tier_groups.values() {
            for (i, &(idx_a, min_a, max_a)) in bounds.iter().enumerate() {
                for &(idx_b, min_b, max_b) in &bounds[i + 1..] {
                    let overlaps = if min_a.is_none() && min_b.is_none() {
                        max_a == max_b
                    } else {
                        let a_start = min_a.unwrap_or(0);
                        let a_end = max_a.unwrap_or(u64::MAX);
                        let b_start = min_b.unwrap_or(0);
                        let b_end = max_b.unwrap_or(u64::MAX);
                        a_start <= a_end && b_start <= b_end && a_start <= b_end && b_start <= a_end
                    };
                    if overlaps {
                        errors.push(format!(
                            "{rel}: pricing_offers[{offer_idx}] has overlapping prompt tier bounds between components[{idx_a}] and components[{idx_b}]"
                        ));
                    }
                }
            }
        }
    }

    if model_pricing_state == Some("published")
        && !legacy_pricing_present
        && !has_published_component
    {
        errors.push(format!(
            "{rel}: pricing_state is 'published' without legacy pricing object, so pricing_offers must contain at least one 'published' component"
        ));
    }

    if model_pricing_state == Some("free")
        && !legacy_pricing_present
        && !has_unconditional_free_component
    {
        errors.push(format!(
            "{rel}: pricing_state is 'free' without legacy pricing object, so pricing_offers must contain at least one unconditional 'free' component"
        ));
    }
}

fn offer_value_has_commercial_scope_restrictions(offer: &serde_json::Value) -> bool {
    !offer["route"].is_null()
        || !offer["operation"].is_null()
        || !offer["region"].is_null()
        || !offer["tier_name"].is_null()
        || !offer["effective_from"].is_null()
        || !offer["effective_until"].is_null()
        || (!offer["billing_mode"].is_null() && offer["billing_mode"].as_str() != Some("sync"))
        || offer["seller_role"].as_str() == Some("third_party_host")
}

fn component_value_is_unconditional_free(comp: &serde_json::Value) -> bool {
    comp["prompt_min_tokens"].is_null()
        && comp["prompt_max_tokens"].is_null()
        && comp["credit_issuer"].is_null()
        && (comp["qualifiers"].is_null()
            || comp["qualifiers"].as_object().is_some_and(|q| q.is_empty()))
}

fn is_token_meter_str(meter: &str) -> bool {
    matches!(
        crate::catalog::parse_billing_meter(meter),
        Ok(crate::pricing_contract::BillingMeter::InputTokens
            | crate::pricing_contract::BillingMeter::OutputTokens
            | crate::pricing_contract::BillingMeter::CachedInputTokens
            | crate::pricing_contract::BillingMeter::CachedOutputTokens
            | crate::pricing_contract::BillingMeter::CacheWriteTokens
            | crate::pricing_contract::BillingMeter::BatchInputTokens
            | crate::pricing_contract::BillingMeter::BatchOutputTokens
            | crate::pricing_contract::BillingMeter::ReasoningTokens
            | crate::pricing_contract::BillingMeter::MultimodalInputTokens(_)
            | crate::pricing_contract::BillingMeter::MultimodalOutputTokens(_))
    )
}

pub fn validate_unpriced_reason_warning(
    warnings: &mut Vec<String>,
    rel: &str,
    data: &serde_json::Value,
) {
    let status = data["status"].as_str().unwrap_or("unknown");
    if status == "retired" {
        return;
    }

    let pricing_is_missing = match data["pricing_state"].as_str() {
        Some("unknown" | "not_published") => true,
        Some("free" | "not_applicable" | "published") => false,
        _ => data["pricing"].as_object().is_none(),
    };

    if pricing_is_missing && optional_string(data, "unpriced_reason").is_none() {
        warnings.push(format!(
            "{rel}: {status} model has missing pricing without unpriced_reason"
        ));
    }
}

fn parse_ymd(value: &str) -> Option<(i32, u32, u32)> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((year, month, day))
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = month as i32;
    let day = day as i32;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146097 + doe - 719468) as i64
}

pub fn days_between(left: &str, right: &str) -> Option<i64> {
    let (left_year, left_month, left_day) = parse_ymd(left)?;
    let (right_year, right_month, right_day) = parse_ymd(right)?;
    Some(
        days_from_civil(right_year, right_month, right_day)
            - days_from_civil(left_year, left_month, left_day),
    )
}

pub fn today_date_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let z = secs / 86400 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn collect_sources(data: &serde_json::Value, rel: &str, index: &mut BTreeMap<String, Vec<String>>) {
    let Some(sources) = data["sources"].as_array() else {
        return;
    };
    for source in sources {
        if let Some(url) = source["url"].as_str() {
            index
                .entry(url.to_string())
                .or_default()
                .push(rel.to_string());
        }
    }
    if let Some(decision_sources) = data["decision_api"]["sources"].as_array() {
        for source in decision_sources {
            if let Some(url) = source["url"].as_str() {
                index
                    .entry(url.to_string())
                    .or_default()
                    .push(rel.to_string());
            }
        }
    }
    if let Some(absence_sources) = data["replacement_absence"]["sources"].as_array() {
        for source in absence_sources {
            if let Some(url) = source["url"].as_str() {
                index
                    .entry(url.to_string())
                    .or_default()
                    .push(rel.to_string());
            }
        }
    }
}

pub fn load_and_validate_providers(
    root: &Path,
    provider_validator: &jsonschema::Validator,
    errors: &mut Vec<String>,
    source_index: &mut BTreeMap<String, Vec<String>>,
    events: &mut Vec<ValidationEvent>,
) -> LoadedProviders {
    let mut loaded = LoadedProviders::default();

    let paths = catalog_yaml_files(root, "providers", "providers/<id>.yaml", 1, errors, events);
    for path in paths {
        let rel = rel_path(root, &path);
        match load_yaml(&path) {
            Err(e) => {
                push_error(errors, events, format!("{rel}: {e}"));
            }
            Ok(data) => {
                let errs: Vec<_> = provider_validator.iter_errors(&data).collect();
                if !errs.is_empty() {
                    for e in errs {
                        push_error(errors, events, format!("{rel}: {e}"));
                    }
                } else {
                    let expected = stem(&path);
                    let actual = data["id"].as_str().unwrap_or_default();
                    if actual != expected {
                        push_error(
                            errors,
                            events,
                            format!("{rel}: id '{actual}' must match filename '{expected}'"),
                        );
                    } else {
                        let before_len = errors.len();
                        validate_url(errors, &rel, "website", data["website"].as_str());
                        validate_url(errors, &rel, "api_docs", data["api_docs"].as_str());
                        for msg in &errors[before_len..] {
                            events.push(ValidationEvent::Error(msg.clone()));
                        }
                        collect_sources(&data, &rel, source_index);
                        loaded.ids.insert(actual.to_string());
                        loaded.meta.insert(
                            actual.to_string(),
                            ProviderMeta {
                                website: optional_string(&data, "website"),
                                api_docs: optional_string(&data, "api_docs"),
                            },
                        );
                        loaded.registry_inputs.insert(
                            actual.to_string(),
                            RegistryProviderInput {
                                display_name: optional_string(&data, "display_name"),
                                api_docs: optional_string(&data, "api_docs"),
                            },
                        );
                        if errors.len() == before_len {
                            events.push(ValidationEvent::Ok(rel));
                        }
                    }
                }
            }
        }
    }

    loaded
}

pub fn validate_catalog_tree_detailed(
    root: &Path,
    _options: &CatalogValidationOptions,
) -> Result<CatalogValidationDetails> {
    anyhow::ensure!(
        root.is_dir(),
        "catalog root is missing or not a directory: {}",
        root.display()
    );

    let provider_validator = load_schema_or_embedded(
        root,
        "schema/provider.schema.json",
        EMBEDDED_PROVIDER_SCHEMA,
    )?;
    let model_validator =
        load_schema_or_embedded(root, "schema/model.schema.json", EMBEDDED_MODEL_SCHEMA)?;

    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut source_index: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut provider_events: Vec<ValidationEvent> = Vec::new();
    let mut model_events: Vec<ValidationEvent> = Vec::new();
    let mut alias_events: Vec<ValidationEvent> = Vec::new();

    let providers = load_and_validate_providers(
        root,
        &provider_validator,
        &mut errors,
        &mut source_index,
        &mut provider_events,
    );

    let mut model_ids: HashMap<String, String> = HashMap::new();
    let mut model_meta: HashMap<String, ModelMeta> = HashMap::new();
    let mut model_values: Vec<serde_json::Value> = Vec::new();
    let mut active_providers: HashSet<String> = HashSet::new();
    let mut replacement_absences: HashMap<String, ReplacementAbsenceMeta> = HashMap::new();
    let mut alias_count = 0usize;

    let model_paths = catalog_yaml_files(
        root,
        "models",
        "models/<provider>/<id>.yaml",
        2,
        &mut errors,
        &mut model_events,
    );
    for path in model_paths {
        let rel = rel_path(root, &path);
        match load_yaml(&path) {
            Err(e) => {
                push_error(&mut errors, &mut model_events, format!("{rel}: {e}"));
            }
            Ok(data) => {
                let errs: Vec<_> = model_validator.iter_errors(&data).collect();
                if !errs.is_empty() {
                    for e in errs {
                        push_error(&mut errors, &mut model_events, format!("{rel}: {e}"));
                    }
                } else {
                    let expected = stem(&path);
                    let actual = data["id"].as_str().unwrap_or_default();
                    if actual != expected {
                        push_error(
                            &mut errors,
                            &mut model_events,
                            format!("{rel}: id '{actual}' must match filename '{expected}'"),
                        );
                    } else {
                        let provider = data["provider"].as_str().unwrap_or_default();
                        if !providers.ids.is_empty() && !providers.ids.contains(provider) {
                            push_error(
                                &mut errors,
                                &mut model_events,
                                format!("{rel}: provider '{provider}' not found in providers/"),
                            );
                        } else {
                            let provider_dir = path
                                .parent()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or_default();

                            if provider != provider_dir {
                                push_error(
                                    &mut errors,
                                    &mut model_events,
                                    format!(
                                        "{rel}: provider '{provider}' must match directory '{provider_dir}'"
                                    ),
                                );
                                continue;
                            }

                            if let Some(previous) = model_ids.get(actual) {
                                push_error(
                                    &mut errors,
                                    &mut model_events,
                                    format!(
                                        "{rel}: duplicate model id '{actual}' already defined in {previous}"
                                    ),
                                );
                                continue;
                            }

                            model_ids.insert(actual.to_string(), rel.clone());

                            let before_err_len = errors.len();
                            validate_sources(&mut errors, &rel, &data);
                            validate_official_confidence_sources(
                                &mut errors,
                                &rel,
                                &data,
                                &providers.meta,
                            );
                            validate_decision_api(&mut errors, &rel, &data);
                            validate_pricing_offers(&mut errors, &rel, &data);
                            let absence_meta =
                                validate_replacement_absence(&mut errors, &rel, &data);
                            for msg in &errors[before_err_len..] {
                                model_events.push(ValidationEvent::Error(msg.clone()));
                            }

                            let before_warn_len = warnings.len();
                            validate_unpriced_reason_warning(&mut warnings, &rel, &data);
                            for msg in &warnings[before_warn_len..] {
                                model_events.push(ValidationEvent::Warning(msg.clone()));
                            }

                            collect_sources(&data, &rel, &mut source_index);
                            let status_str = data["status"].as_str().unwrap_or_default();
                            if matches!(status_str, "active" | "deprecating") {
                                active_providers.insert(provider.to_string());
                            }
                            if let Some(meta) = absence_meta {
                                replacement_absences.insert(actual.to_string(), meta);
                            }
                            model_meta.insert(
                                actual.to_string(),
                                ModelMeta {
                                    path: path.clone(),
                                    status: data["status"].as_str().unwrap_or_default().to_string(),
                                    replacement: optional_string(&data, "replacement"),
                                    release_date: optional_string(&data, "release_date"),
                                    deprecation_date: optional_string(&data, "deprecation_date"),
                                    sunset_date: optional_string(&data, "sunset_date"),
                                    parameters_supported: string_array(
                                        &data,
                                        &["parameters", "supported"],
                                    ),
                                    parameters_rejected: string_array(
                                        &data,
                                        &["parameters", "rejected"],
                                    ),
                                    parameters_deprecated: string_array(
                                        &data,
                                        &["parameters", "deprecated_for_this_model"],
                                    ),
                                },
                            );
                            model_values.push(data);
                            if errors.len() == before_err_len {
                                model_events.push(ValidationEvent::Ok(rel));
                            }
                        }
                    }
                }
            }
        }
    }

    let mut ordered_meta: Vec<_> = model_meta.iter().collect();
    ordered_meta.sort_by(|(_, a), (_, b)| a.path.cmp(&b.path));
    for (id, meta) in ordered_meta {
        let rel = rel_path(root, &meta.path);
        let before_err_len = errors.len();
        let provider_dir = meta
            .path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let absence_opt = if matches!(
            meta.status.as_str(),
            "deprecating" | "deprecated" | "retired"
        ) && meta.replacement.is_none()
        {
            replacement_absences.get(id.as_str())
        } else {
            None
        };

        if let Some(absence) = absence_opt {
            if absence.reason_code == "provider_discontinued"
                && active_providers.contains(provider_dir)
            {
                let msg = format!(
                    "{rel}: replacement_absence.reason_code is 'provider_discontinued' but provider '{provider_dir}' still has active or deprecating models"
                );
                errors.push(msg.clone());
                model_events.push(ValidationEvent::Error(msg));
            } else {
                let msg = format!(
                    "{rel}: {} model has no documented replacement ({}: {})",
                    meta.status, absence.reason_code, absence.summary
                );
                warnings.push(msg.clone());
                model_events.push(ValidationEvent::Warning(msg));
            }
        } else {
            validate_lifecycle_replacement(&mut errors, &rel, meta, &model_ids);
        }
        validate_date_order(
            &mut errors,
            &rel,
            "release_date",
            &meta.release_date,
            "deprecation_date",
            &meta.deprecation_date,
        );
        validate_date_order(
            &mut errors,
            &rel,
            "deprecation_date",
            &meta.deprecation_date,
            "sunset_date",
            &meta.sunset_date,
        );
        validate_date_order(
            &mut errors,
            &rel,
            "release_date",
            &meta.release_date,
            "sunset_date",
            &meta.sunset_date,
        );
        validate_no_parameter_overlap(&mut errors, &rel, meta);

        for msg in &errors[before_err_len..] {
            model_events.push(ValidationEvent::Error(msg.clone()));
        }
    }

    let aliases_path = root.join("aliases.yaml");
    let aliases_problem = match inspect_catalog_path(&aliases_path) {
        Ok(Some(meta)) if meta.is_file() => None,
        Ok(Some(_)) => Some("must be a regular file".to_string()),
        Ok(None) => Some("required catalog file does not exist".to_string()),
        Err(e) => Some(format!("{e:#}")),
    };
    let aliases_exists = aliases_problem.is_none();
    if let Some(problem) = aliases_problem {
        push_error(
            &mut errors,
            &mut alias_events,
            format!("aliases.yaml: {problem}"),
        );
    } else {
        let known_ids: HashSet<String> = model_meta.keys().cloned().collect();
        let raw_aliases = std::fs::read_to_string(&aliases_path)
            .with_context(|| format!("reading {}", aliases_path.display()))?;

        for alias in duplicate_alias_keys(&raw_aliases) {
            push_error(
                &mut errors,
                &mut alias_events,
                format!("aliases.yaml: duplicate alias '{alias}'"),
            );
        }

        match load_yaml(&aliases_path) {
            Err(e) => {
                push_error(&mut errors, &mut alias_events, format!("aliases.yaml: {e}"));
            }
            Ok(data) => {
                // `aliases:` without entries is an explicit empty map. Anything else that is not a
                // mapping would drop every alias without notice.
                let declared = data.as_object().and_then(|top| top.get("aliases"));
                if !declared.is_some_and(|value| value.is_object() || value.is_null()) {
                    push_error(
                        &mut errors,
                        &mut alias_events,
                        "aliases.yaml: missing or malformed top-level 'aliases' mapping"
                            .to_string(),
                    );
                }
                if let Some(aliases) = data["aliases"].as_object() {
                    alias_count = aliases.len();
                    let mut entries: Vec<_> = aliases.iter().collect();
                    entries.sort_by_key(|(k, _)| k.as_str());
                    let alias_keys: HashSet<_> = aliases.keys().map(|key| key.as_str()).collect();
                    for (alias, target) in entries {
                        let t = target.as_str().unwrap_or_default();
                        if known_ids.contains(alias.as_str()) {
                            push_error(
                                &mut errors,
                                &mut alias_events,
                                format!("aliases.yaml: alias '{alias}' must not shadow a model id"),
                            );
                            continue;
                        }
                        if alias_keys.contains(t) {
                            push_error(
                                &mut errors,
                                &mut alias_events,
                                format!(
                                    "aliases.yaml: '{alias}' \u{2192} '{t}' creates an alias chain"
                                ),
                            );
                            continue;
                        }
                        if !known_ids.contains(t) {
                            push_error(
                                &mut errors,
                                &mut alias_events,
                                format!(
                                    "aliases.yaml: '{alias}' \u{2192} '{t}' does not match any model id"
                                ),
                            );
                        } else if let Some(target_meta) = model_meta.get(t) {
                            if target_meta.status == "retired" {
                                push_error(
                                    &mut errors,
                                    &mut alias_events,
                                    format!(
                                        "aliases.yaml: '{alias}' \u{2192} '{t}' points to retired model"
                                    ),
                                );
                                continue;
                            }
                            let before_err_len = errors.len();
                            validate_alias_target_status(&mut errors, alias, t, target_meta);
                            for msg in &errors[before_err_len..] {
                                alias_events.push(ValidationEvent::Error(msg.clone()));
                            }
                            if errors.len() == before_err_len {
                                alias_events
                                    .push(ValidationEvent::Ok(format!("{alias} \u{2192} {t}")));
                            }
                        } else {
                            alias_events.push(ValidationEvent::Ok(format!("{alias} \u{2192} {t}")));
                        }
                    }
                }
            }
        }
    }

    let report = CatalogValidationReport {
        valid: errors.is_empty(),
        provider_count: providers.ids.len(),
        model_count: model_values.len(),
        alias_count,
        errors,
        warnings,
    };

    Ok(CatalogValidationDetails {
        report,
        providers,
        model_values,
        source_index,
        aliases_exists,
        provider_events,
        model_events,
        alias_events,
    })
}

pub fn validate_catalog_tree_with_options(
    root: &Path,
    options: &CatalogValidationOptions,
) -> Result<CatalogValidationReport> {
    Ok(validate_catalog_tree_detailed(root, options)?.report)
}

pub fn validate_catalog_tree(root: &Path) -> Result<CatalogValidationReport> {
    validate_catalog_tree_with_options(root, &CatalogValidationOptions::default())
}

pub fn validate_catalog_tree_for_staging(root: &Path) -> Result<CatalogValidationReport> {
    validate_catalog_tree(root)
}

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Serialize;
use walkdir::WalkDir;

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

fn yaml_files_in(dir: &Path) -> Vec<PathBuf> {
    if !dir.exists() {
        return vec![];
    }
    let mut paths: Vec<_> = WalkDir::new(dir)
        .max_depth(1)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "yaml"))
        .map(|e| e.path().to_path_buf())
        .collect();
    paths.sort();
    paths
}

fn yaml_files_recursive(dir: &Path) -> Vec<PathBuf> {
    if !dir.exists() {
        return vec![];
    }
    let mut paths: Vec<_> = WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "yaml"))
        .map(|e| e.path().to_path_buf())
        .collect();
    paths.sort();
    paths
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

fn is_http_url(value: &str) -> bool {
    let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    else {
        return false;
    };

    rest.contains('.') && !rest.contains(char::is_whitespace)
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
    let Some(sources) = data["sources"].as_array() else {
        return;
    };

    for (index, source) in sources.iter().enumerate() {
        validate_url(
            errors,
            rel,
            &format!("sources[{index}].url"),
            source["url"].as_str(),
        );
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

fn is_positive_decimal(rate: &str) -> bool {
    let trimmed = rate.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut seen_dot = false;
    let mut seen_digit = false;
    let mut seen_nonzero = false;
    for byte in trimmed.bytes() {
        match byte {
            b'0' => seen_digit = true,
            b'1'..=b'9' => {
                seen_digit = true;
                seen_nonzero = true;
            }
            b'.' if !seen_dot => seen_dot = true,
            _ => return false,
        }
    }
    seen_digit && seen_nonzero
}

pub fn validate_pricing_offers(errors: &mut Vec<String>, rel: &str, data: &serde_json::Value) {
    let model_pricing_state = data["pricing_state"].as_str();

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

    let Some(offers) = data["pricing_offers"].as_array() else {
        return;
    };

    type TierKey = (String, String, String, BTreeMap<String, String>);
    type TierEntry = (usize, Option<u64>, Option<u64>);

    for (offer_idx, offer) in offers.iter().enumerate() {
        let effective_from = optional_string(offer, "effective_from");
        let effective_until = optional_string(offer, "effective_until");
        validate_date_order(
            errors,
            rel,
            &format!("pricing_offers[{offer_idx}].effective_from"),
            &effective_from,
            &format!("pricing_offers[{offer_idx}].effective_until"),
            &effective_until,
        );

        let Some(components) = offer["components"].as_array() else {
            continue;
        };

        let mut tier_groups: BTreeMap<TierKey, Vec<TierEntry>> = BTreeMap::new();

        for (comp_idx, comp) in components.iter().enumerate() {
            let comp_prefix = format!("{rel}: pricing_offers[{offer_idx}].components[{comp_idx}]");
            let state = comp["state"].as_str().unwrap_or_default();
            let rate = optional_string(comp, "rate");
            let currency = optional_string(comp, "currency");
            let credit_issuer = optional_string(comp, "credit_issuer");

            if currency.is_some() && credit_issuer.is_some() {
                errors.push(format!(
                    "{comp_prefix} cannot specify both 'currency' and 'credit_issuer'"
                ));
            }
            if let Some(issuer) = &credit_issuer
                && issuer.trim().is_empty()
            {
                errors.push(format!(
                    "{comp_prefix} credit_issuer must not be empty or whitespace"
                ));
            }

            let meter_str = optional_string(comp, "meter").filter(|s| !s.trim().is_empty());
            let unit_str = optional_string(comp, "unit").filter(|s| !s.trim().is_empty());
            if meter_str.is_none() {
                errors.push(format!("{comp_prefix} must specify a non-empty 'meter'"));
            }
            if unit_str.is_none() {
                errors.push(format!("{comp_prefix} must specify a non-empty 'unit'"));
            }
            if comp["denominator"].as_u64().is_none_or(|d| d == 0) {
                errors.push(format!(
                    "{comp_prefix} must specify a positive integer 'denominator' (>= 1)"
                ));
            }
            if let (Some(meter_raw), Some(unit_raw)) = (meter_str.as_deref(), unit_str.as_deref()) {
                match (
                    crate::catalog::parse_billing_meter(meter_raw),
                    crate::catalog::parse_billing_unit(unit_raw),
                ) {
                    (Ok(meter), Ok(unit)) => {
                        if !meter.is_unit_compatible(&unit) {
                            errors.push(format!(
                                "{comp_prefix} has incompatible meter '{meter_raw}' and unit '{unit_raw}'"
                            ));
                        }
                    }
                    (Err(err), _) | (_, Err(err)) => {
                        errors.push(format!("{comp_prefix} has invalid meter or unit: {err}"));
                    }
                }
            }

            match state {
                "unknown" | "not_published" | "not_applicable" => {
                    if !comp["rate"].is_null() {
                        errors.push(format!(
                            "{comp_prefix} with state '{state}' must not specify a rate"
                        ));
                    }
                }
                "published" => {
                    match &rate {
                        None => {
                            errors.push(format!(
                                "{comp_prefix} with state 'published' must specify a rate"
                            ));
                        }
                        Some(rate_str) if !is_positive_decimal(rate_str) => {
                            errors.push(format!(
                                "{comp_prefix} with state 'published' must have a positive rate (got '{rate_str}'; use state 'free' for zero)"
                            ));
                        }
                        Some(_) => {}
                    }
                    if currency.is_none() && credit_issuer.is_none() {
                        errors.push(format!(
                            "{comp_prefix} with state 'published' must specify either 'currency' or 'credit_issuer'"
                        ));
                    }
                }
                "free" => {
                    if let Some(rate_str) = &rate
                        && is_positive_decimal(rate_str)
                    {
                        errors.push(format!(
                            "{comp_prefix} with state 'free' cannot have positive rate '{rate_str}'"
                        ));
                    }
                }
                _ => {}
            }

            if model_pricing_state == Some("free")
                && let Some(rate_str) = &rate
                && is_positive_decimal(rate_str)
            {
                errors.push(format!(
                    "{comp_prefix} cannot have positive rate '{rate_str}' when pricing_state is 'free'"
                ));
            }

            if let Some(source_url) = optional_string(comp, "source_url") {
                validate_url(
                    errors,
                    rel,
                    &format!("pricing_offers[{offer_idx}].components[{comp_idx}].source_url"),
                    Some(&source_url),
                );
            }

            let min_val = &comp["prompt_min_tokens"];
            let max_val = &comp["prompt_max_tokens"];
            let min_tokens = min_val.as_u64();
            let max_tokens = max_val.as_u64();

            if !min_val.is_null() && min_tokens.is_none() {
                errors.push(format!(
                    "{comp_prefix} has invalid prompt_min_tokens (must be integer >= 0)"
                ));
            }
            if !max_val.is_null() && max_tokens.is_none_or(|v| v == 0) {
                errors.push(format!(
                    "{comp_prefix} has invalid prompt_max_tokens (must be integer >= 1)"
                ));
            }
            if let (Some(min_t), Some(max_t)) = (min_tokens, max_tokens)
                && min_t > max_t
            {
                errors.push(format!(
                    "{comp_prefix} has prompt_min_tokens ({min_t}) > prompt_max_tokens ({max_t})"
                ));
            }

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
}

pub fn load_and_validate_providers(
    root: &Path,
    provider_validator: &jsonschema::Validator,
    errors: &mut Vec<String>,
    source_index: &mut BTreeMap<String, Vec<String>>,
    events: &mut Vec<ValidationEvent>,
) -> LoadedProviders {
    let mut loaded = LoadedProviders::default();

    for path in yaml_files_in(&root.join("providers")) {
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
    let mut alias_count = 0usize;

    for path in yaml_files_recursive(&root.join("models")) {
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
                            validate_pricing_offers(&mut errors, &rel, &data);
                            for msg in &errors[before_err_len..] {
                                model_events.push(ValidationEvent::Error(msg.clone()));
                            }

                            let before_warn_len = warnings.len();
                            validate_unpriced_reason_warning(&mut warnings, &rel, &data);
                            for msg in &warnings[before_warn_len..] {
                                model_events.push(ValidationEvent::Warning(msg.clone()));
                            }

                            collect_sources(&data, &rel, &mut source_index);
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

    let mut ordered_meta: Vec<_> = model_meta.values().collect();
    ordered_meta.sort_by(|a, b| a.path.cmp(&b.path));
    for meta in ordered_meta {
        let rel = rel_path(root, &meta.path);
        let before_err_len = errors.len();

        validate_lifecycle_replacement(&mut errors, &rel, meta, &model_ids);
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
    let aliases_exists = aliases_path.exists();
    if aliases_exists {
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

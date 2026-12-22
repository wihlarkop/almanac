use crate::{
    catalog::{
        CatalogStats, EndpointFamily, Model, ModelPriceStat, ModelStatus, PricingState, Provider,
        ReplacementAbsenceReason,
    },
    scope::CatalogScope,
};
use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsStr,
    io::ErrorKind,
    ops::Deref,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use time::OffsetDateTime;
use tokio::sync::RwLock;
use walkdir::WalkDir;

/// Upper bound on integrity problems listed in one load error.
const MAX_REPORTED_PROBLEMS: usize = 20;
/// Catalog directories, the only accepted record layout in each, and the depth of that layout.
const CATALOG_DIRS: [(&str, &str, usize); 2] = [
    ("providers", "providers/<id>.yaml", 1),
    ("models", "models/<provider>/<id>.yaml", 2),
];
const ALIASES_FILE: &str = "aliases.yaml";
/// Attempts to observe a catalog that is not being updated. Commands such as `git status` hold the
/// Git index lock for a moment, so one observation alone would fail loads for no good reason.
const READ_ATTEMPTS: usize = 3;
const READ_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Contents of every catalog file, keyed by path relative to the resolved `DATA_DIR`.
type CatalogFiles = BTreeMap<PathBuf, Vec<u8>>;

pub struct AppState {
    pub providers: Vec<Provider>,
    pub models: Vec<Model>,
    pub aliases: HashMap<String, String>,
    pub providers_by_id: HashMap<String, usize>,
    pub models_by_id: HashMap<String, usize>,
    /// Every catalog entry sharing an unqualified model id. Callers that accept
    /// unqualified identities must reject ids with more than one candidate.
    pub model_indices_by_id: HashMap<String, Vec<usize>>,
    pub models_by_provider_id: HashMap<(String, String), usize>,
    pub model_indices_by_provider_id: HashMap<(String, String), Vec<usize>>,
    pub etag: String,
    pub loaded_at: OffsetDateTime,
    pub stats: CatalogStats,
}

/// Immutable catalog state and its process-local publication generation.
/// The generation advances on every successful reload, even when catalog content is unchanged.
pub struct CatalogSnapshot {
    pub generation: u128,
    pub state: Arc<AppState>,
}

impl CatalogSnapshot {
    pub fn initial(state: AppState) -> Self {
        let started_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let process_id = u128::from(std::process::id());
        Self {
            // Include a process-specific startup value because Redis may retain entries across
            // server restarts while the catalog content hash remains unchanged.
            generation: started_at ^ (process_id << 64),
            state: Arc::new(state),
        }
    }
}

impl Deref for CatalogSnapshot {
    type Target = AppState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

pub type SharedCatalogState = Arc<RwLock<Arc<CatalogSnapshot>>>;

pub async fn publish_snapshot(
    shared: &SharedCatalogState,
    state: AppState,
) -> Arc<CatalogSnapshot> {
    let mut current = shared.write().await;
    let snapshot = Arc::new(CatalogSnapshot {
        generation: current.generation.saturating_add(1),
        state: Arc::new(state),
    });
    *current = Arc::clone(&snapshot);
    snapshot
}

pub fn load_state(data_dir: &Path) -> Result<AppState> {
    load_state_with_scope(data_dir, &CatalogScope::disabled())
}

pub fn load_state_with_scope(data_dir: &Path, scope: &CatalogScope) -> Result<AppState> {
    let files = read_stable_catalog_files(data_dir)?;
    let providers: Vec<(PathBuf, Provider)> = parse_records(&files, "providers")?;
    let models: Vec<(PathBuf, Model)> = parse_records(&files, "models")?;
    let aliases = parse_aliases(&files)?;
    validate_catalog_integrity(&providers, &models, &aliases)?;

    let providers = providers
        .into_iter()
        .map(|(_, provider)| provider)
        .collect();
    let models = models
        .into_iter()
        .map(|(_, mut model)| {
            fill_legacy_metadata_states(&mut model);
            model
        })
        .collect();
    let scoped = scope.apply(providers, models, aliases)?;

    build_state(scoped.providers, scoped.models, scoped.aliases)
}

fn fill_legacy_metadata_states(model: &mut Model) {
    use crate::catalog::MetadataState;

    if model.context_window_state.is_none() {
        model.context_window_state = Some(if model.context_window.is_some() {
            MetadataState::Known
        } else {
            MetadataState::Unknown
        });
    }
    if model.max_output_tokens_state.is_none() {
        model.max_output_tokens_state = Some(if model.max_output_tokens.is_some() {
            MetadataState::Known
        } else {
            MetadataState::Unknown
        });
    }
    if model.modalities_state.is_none() {
        model.modalities_state = Some(if model.modalities.is_some() {
            MetadataState::Known
        } else {
            MetadataState::Unknown
        });
    }
    if model.capabilities_state.is_none() {
        model.capabilities_state = Some(if model.capabilities.is_empty() {
            MetadataState::Unknown
        } else {
            MetadataState::Known
        });
    }
    if model.parameters_state.is_none() {
        let has_parameter_facts = !model.parameters.supported.is_empty()
            || !model.parameters.rejected.is_empty()
            || !model.parameters.deprecated_for_this_model.is_empty();
        model.parameters_state = Some(if has_parameter_facts {
            MetadataState::Known
        } else {
            MetadataState::Unknown
        });
    }
    if model.pricing_state.is_none() {
        model.pricing_state = Some(match &model.pricing {
            None => {
                if model.has_published_offer_component() {
                    PricingState::Published
                } else {
                    PricingState::Unknown
                }
            }
            // Historical zeroes can be placeholders. Only an explicit state
            // may classify a model as free; preserve the old numeric payload.
            Some(pricing) if pricing.is_free() => PricingState::Unknown,
            Some(_) => PricingState::Published,
        });
    }
}

fn build_state(
    providers: Vec<Provider>,
    models: Vec<Model>,
    aliases: HashMap<String, String>,
) -> Result<AppState> {
    // The revision represents the full loaded snapshot, including aliases.
    // Canonicalize record ordering and JSON object keys so HashMap iteration
    // and filesystem enumeration cannot change the revision between loads.
    let mut canonical_providers = providers.iter().collect::<Vec<_>>();
    canonical_providers.sort_by(|left, right| left.id.cmp(&right.id));
    let mut canonical_models = models.iter().collect::<Vec<_>>();
    canonical_models.sort_by(|left, right| {
        left.provider
            .cmp(&right.provider)
            .then_with(|| left.id.cmp(&right.id))
    });
    let canonical_aliases = aliases.iter().collect::<std::collections::BTreeMap<_, _>>();
    let canonical_snapshot = serde_json::json!({
        "providers": canonical_providers,
        "models": canonical_models,
        "aliases": canonical_aliases,
    });
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_vec(&canonical_snapshot)?);
    let etag = format!("\"{}\"", hex::encode(hasher.finalize()));
    let providers_by_id = providers
        .iter()
        .enumerate()
        .map(|(index, provider)| (provider.id.clone(), index))
        .collect();
    let mut models_by_id = HashMap::new();
    let mut model_indices_by_id: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, model) in models.iter().enumerate() {
        model_indices_by_id
            .entry(model.id.clone())
            .or_default()
            .push(index);
    }
    for (id, indices) in &model_indices_by_id {
        if let [index] = indices.as_slice() {
            models_by_id.insert(id.clone(), *index);
        }
    }
    let mut model_indices_by_provider_id: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (index, model) in models.iter().enumerate() {
        model_indices_by_provider_id
            .entry((model.provider.clone(), model.id.clone()))
            .or_default()
            .push(index);
    }
    let models_by_provider_id = model_indices_by_provider_id
        .iter()
        .filter_map(|(identity, indices)| {
            if let [index] = indices.as_slice() {
                Some((identity.clone(), *index))
            } else {
                None
            }
        })
        .collect();
    let loaded_at = OffsetDateTime::now_utc();
    let stats = compute_stats(&models, &providers, loaded_at);

    Ok(AppState {
        providers,
        models,
        aliases,
        providers_by_id,
        models_by_id,
        model_indices_by_id,
        models_by_provider_id,
        model_indices_by_provider_id,
        etag,
        loaded_at,
        stats,
    })
}

fn compute_stats(
    models: &[Model],
    providers: &[Provider],
    loaded_at: OffsetDateTime,
) -> CatalogStats {
    let mut models_by_status: HashMap<String, usize> = HashMap::new();
    let mut models_by_provider: HashMap<String, usize> = HashMap::new();
    let mut models_by_endpoint_family: HashMap<String, usize> = HashMap::new();
    let mut models_by_input_modality: HashMap<String, usize> = HashMap::new();
    let mut models_by_output_modality: HashMap<String, usize> = HashMap::new();
    let mut models_by_confidence: HashMap<String, usize> = HashMap::new();
    let mut free_models = 0usize;
    let mut decision_models = 0usize;
    let mut models_without_pricing = 0usize;
    let mut cheapest_input: Option<ModelPriceStat> = None;
    let mut most_expensive_input: Option<ModelPriceStat> = None;
    let mut cheapest_output: Option<ModelPriceStat> = None;
    let mut most_expensive_output: Option<ModelPriceStat> = None;
    let mut comparable_price_currencies = HashSet::new();

    for model in models {
        *models_by_status
            .entry(model.status.as_str().to_string())
            .or_insert(0) += 1;
        *models_by_provider
            .entry(model.provider.clone())
            .or_insert(0) += 1;
        *models_by_endpoint_family
            .entry(model.endpoint_family.as_str().to_string())
            .or_insert(0) += 1;
        *models_by_confidence
            .entry(model.confidence.as_str().to_string())
            .or_insert(0) += 1;
        if model.supports_native_decisions() {
            decision_models += 1;
        }
        if let Some(modalities) = &model.modalities {
            for m in &modalities.input {
                *models_by_input_modality.entry(m.clone()).or_insert(0) += 1;
            }
            for m in &modalities.output {
                *models_by_output_modality.entry(m.clone()).or_insert(0) += 1;
            }
        }

        if model.is_known_free() {
            free_models += 1;
        } else if model.pricing_is_missing() {
            models_without_pricing += 1;
        } else if let Some(p) = model
            .pricing
            .as_ref()
            .filter(|_| model.has_comparable_token_pricing())
        {
            comparable_price_currencies.insert(p.currency.clone());
            let stat_in = ModelPriceStat {
                model_id: model.id.clone(),
                provider: model.provider.clone(),
                price: p.input,
            };
            cheapest_input = Some(match cheapest_input.take() {
                None => stat_in.clone(),
                Some(prev) => {
                    if p.input < prev.price {
                        stat_in.clone()
                    } else {
                        prev
                    }
                }
            });
            most_expensive_input = Some(match most_expensive_input.take() {
                None => stat_in,
                Some(prev) => {
                    if p.input > prev.price {
                        ModelPriceStat {
                            model_id: model.id.clone(),
                            provider: model.provider.clone(),
                            price: p.input,
                        }
                    } else {
                        prev
                    }
                }
            });
            let stat_out = ModelPriceStat {
                model_id: model.id.clone(),
                provider: model.provider.clone(),
                price: p.output,
            };
            cheapest_output = Some(match cheapest_output.take() {
                None => stat_out.clone(),
                Some(prev) => {
                    if p.output < prev.price {
                        stat_out.clone()
                    } else {
                        prev
                    }
                }
            });
            most_expensive_output = Some(match most_expensive_output.take() {
                None => stat_out,
                Some(prev) => {
                    if p.output > prev.price {
                        ModelPriceStat {
                            model_id: model.id.clone(),
                            provider: model.provider.clone(),
                            price: p.output,
                        }
                    } else {
                        prev
                    }
                }
            });
        }
    }

    let last_updated = loaded_at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();

    CatalogStats {
        total_models: models.len(),
        total_providers: providers.len(),
        models_by_status,
        models_by_provider,
        models_by_endpoint_family,
        models_by_input_modality,
        models_by_output_modality,
        models_by_confidence,
        free_models,
        decision_models,
        models_without_pricing,
        cheapest_input: (comparable_price_currencies.len() == 1)
            .then_some(cheapest_input)
            .flatten(),
        most_expensive_input: (comparable_price_currencies.len() == 1)
            .then_some(most_expensive_input)
            .flatten(),
        cheapest_output: (comparable_price_currencies.len() == 1)
            .then_some(cheapest_output)
            .flatten(),
        most_expensive_output: (comparable_price_currencies.len() == 1)
            .then_some(most_expensive_output)
            .flatten(),
        last_updated,
    }
}

/// Reads the whole catalog into memory. Every failure is retried, because an update that is still
/// running can also show up as a missing or locked file.
fn read_stable_catalog_files(data_dir: &Path) -> Result<CatalogFiles> {
    let mut attempt = 1;
    loop {
        match read_unchanged_catalog_files(data_dir) {
            Err(_) if attempt < READ_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(READ_RETRY_DELAY);
            }
            result => return result,
        }
    }
}

/// Reads all catalog files and fails if they changed meanwhile.
///
/// The files are read twice, with the Git lock checked in between. If no lock is held at that moment
/// and both reads are identical, every file had the returned content at that moment. An in-place
/// update by another tool that pauses there is not detectable. Switching `DATA_DIR` as a symlink
/// between complete release directories avoids that case.
fn read_unchanged_catalog_files(data_dir: &Path) -> Result<CatalogFiles> {
    // DATA_DIR itself may be a symlink. Resolving it once keeps every read of this attempt in the
    // same release directory, even if the link is switched in the meantime.
    let root = data_dir
        .canonicalize()
        .with_context(|| format!("resolving catalog directory '{}'", data_dir.display()))?;
    let updating = |reason: String| {
        format!(
            "catalog in '{}' is being updated: {reason}; load it again after the update has finished",
            root.display()
        )
    };

    let first_read = read_catalog_files(&root);
    if let Some(lock) = held_git_index_lock(&root)? {
        let message = updating(format!("Git lock file '{}' exists", lock.display()));
        return Err(match first_read {
            Ok(_) => anyhow!(message),
            Err(error) => error.context(message),
        });
    }
    let files = first_read?;
    let current = read_catalog_files(&root)?;
    let changed = files
        .keys()
        .chain(current.keys())
        .find(|path| files.get(*path) != current.get(*path));
    if let Some(path) = changed {
        bail!(updating(format!(
            "{} changed while it was being read",
            path.display()
        )));
    }
    Ok(files)
}

/// Path of the Git index lock when one is held for the working tree that contains `root`. Git holds
/// it while it rewrites working tree files.
fn held_git_index_lock(root: &Path) -> Result<Option<PathBuf>> {
    for dir in root.ancestors() {
        let dot_git = dir.join(".git");
        let git_dir = match std::fs::metadata(&dot_git) {
            Ok(metadata) if metadata.is_dir() => dot_git,
            // Linked worktrees and submodules have a `.git` file that points to the real directory.
            Ok(_) => {
                let raw = std::fs::read_to_string(&dot_git)
                    .with_context(|| format!("reading {}", dot_git.display()))?;
                let target = raw
                    .trim()
                    .strip_prefix("gitdir:")
                    .with_context(|| format!("{} is not a Git link file", dot_git.display()))?;
                dir.join(target.trim())
            }
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("inspecting {}", dot_git.display()));
            }
        };
        let lock = git_dir.join("index.lock");
        return match std::fs::symlink_metadata(&lock) {
            Ok(_) => Ok(Some(lock)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("inspecting {}", lock.display())),
        };
    }
    Ok(None)
}

/// Reads every catalog record below `root`. Links, special files and YAML files outside the accepted
/// layout abort the load, so a snapshot can never silently miss a record.
fn read_catalog_files(root: &Path) -> Result<CatalogFiles> {
    let mut files = CatalogFiles::new();
    for (name, layout, record_depth) in CATALOG_DIRS {
        let dir = root.join(name);
        if !inspect_required(&dir, "directory")?.is_dir() {
            bail!(
                "required catalog path '{}' is not a directory",
                dir.display()
            );
        }
        let mut has_records = false;
        for entry in WalkDir::new(&dir).min_depth(1) {
            let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(path)
                .with_context(|| format!("inspecting {}", path.display()))?;
            reject_link_or_special(path, &metadata)?;
            if !looks_like_yaml(entry.file_name()) {
                continue;
            }
            if !metadata.is_file()
                || entry.depth() != record_depth
                || path.extension().is_none_or(|extension| extension != "yaml")
            {
                bail!(
                    "{}: misplaced catalog record, expected a file at {layout}",
                    path.display()
                );
            }
            has_records = true;
            files.insert(
                path.strip_prefix(root)?.to_path_buf(),
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?,
            );
        }
        if !has_records {
            bail!(
                "required catalog directory '{}' contains no .yaml files",
                dir.display()
            );
        }
    }

    let aliases = root.join(ALIASES_FILE);
    if !inspect_required(&aliases, "file")?.is_file() {
        bail!(
            "required catalog path '{}' is not a file",
            aliases.display()
        );
    }
    let bytes =
        std::fs::read(&aliases).with_context(|| format!("reading {}", aliases.display()))?;
    files.insert(PathBuf::from(ALIASES_FILE), bytes);
    Ok(files)
}

fn inspect_required(path: &Path, kind: &str) -> Result<std::fs::Metadata> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            bail!(
                "required catalog {kind} '{}' does not exist",
                path.display()
            )
        }
        Err(error) => {
            return Err(error).with_context(|| format!("inspecting {}", path.display()));
        }
    };
    reject_link_or_special(path, &metadata)?;
    Ok(metadata)
}

fn reject_link_or_special(path: &Path, metadata: &std::fs::Metadata) -> Result<()> {
    if metadata.file_type().is_symlink() || is_reparse_point(metadata) {
        bail!(
            "{}: links are not allowed inside the catalog, only DATA_DIR itself may be a symlink",
            path.display()
        );
    }
    if !metadata.is_dir() && !metadata.is_file() {
        bail!("{}: not a regular file or directory", path.display());
    }
    Ok(())
}

#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// Matches `.yml` and upper-case variants too, because those are records that would otherwise be
/// skipped without notice.
fn looks_like_yaml(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    name.ends_with(".yaml") || name.ends_with(".yml")
}

fn utf8<'a>(path: &Path, bytes: &'a [u8]) -> Result<&'a str> {
    std::str::from_utf8(bytes).with_context(|| format!("reading {}", path.display()))
}

/// Parses the records of one catalog directory in path order.
fn parse_records<T>(files: &CatalogFiles, dir: &str) -> Result<Vec<(PathBuf, T)>>
where
    T: serde::de::DeserializeOwned,
{
    files
        .iter()
        .filter(|(path, _)| path.starts_with(dir))
        .map(|(path, bytes)| {
            let record = serde_saphyr::from_str(utf8(path, bytes)?)
                .with_context(|| format!("parsing {}", path.display()))?;
            Ok((path.clone(), record))
        })
        .collect()
}

/// Parses the alias map. Duplicate alias keys are rejected by the YAML parser itself.
fn parse_aliases(files: &CatalogFiles) -> Result<HashMap<String, String>> {
    let path = Path::new(ALIASES_FILE);
    let bytes = files
        .get(path)
        .with_context(|| format!("required catalog file '{ALIASES_FILE}' was not read"))?;
    let val: serde_json::Value = serde_saphyr::from_str_with_options(
        utf8(path, bytes)?,
        serde_saphyr::options! { strict_booleans: true },
    )
    .with_context(|| format!("parsing {ALIASES_FILE}"))?;
    let entries = match val.as_object().and_then(|root| root.get("aliases")) {
        Some(serde_json::Value::Object(entries)) => entries,
        // `aliases:` with every entry removed or commented out is an explicit empty map.
        Some(serde_json::Value::Null) => return Ok(HashMap::new()),
        Some(_) => bail!("{ALIASES_FILE}: 'aliases' must be a mapping"),
        None => bail!("{ALIASES_FILE}: missing required top-level 'aliases' mapping"),
    };
    entries
        .iter()
        .map(|(alias, target)| {
            let target = target.as_str().with_context(|| {
                format!("{ALIASES_FILE}: alias '{alias}' must map to a model id string")
            })?;
            Ok((alias.clone(), target.to_string()))
        })
        .collect()
}

/// Rejects catalogs whose identities, references or lifecycle facts are inconsistent.
///
/// This runs on the complete catalog, before scoping. A scope may legitimately hide the target of a
/// replacement or alias, so checking afterwards would reject valid scoped deployments.
///
/// The rules mirror `scraper/src/catalog_validate.rs`, with one difference in identity rules: the same
/// unqualified model id under different providers is allowed, because the API reports such ids as
/// ambiguous. An unqualified alias target or replacement must still match exactly one model. Schema,
/// official source and detailed offer rules are enforced by the validator only.
fn validate_catalog_integrity(
    providers: &[(PathBuf, Provider)],
    models: &[(PathBuf, Model)],
    aliases: &HashMap<String, String>,
) -> Result<()> {
    let mut problems = Vec::new();

    let mut provider_paths: HashMap<&str, &Path> = HashMap::new();
    for (path, provider) in providers {
        let id = provider.id.as_str();
        let file = path.display();
        if path_name(path.file_stem()) != id {
            problems.push(format!(
                "{file}: provider id '{id}' must match the filename"
            ));
        }
        if let Some(previous) = provider_paths.insert(id, path) {
            problems.push(format!(
                "{file}: duplicate provider id '{id}', already defined in {}",
                previous.display()
            ));
        }
        for url in [Some(&provider.website), provider.api_docs.as_ref()]
            .into_iter()
            .flatten()
        {
            if !is_http_url(url) {
                problems.push(format!("{file}: '{url}' must be an http(s) URL"));
            }
        }
    }

    let mut model_paths: HashMap<(&str, &str), &Path> = HashMap::new();
    let mut models_by_id: HashMap<&str, Vec<&Model>> = HashMap::new();
    let mut live_providers: HashSet<&str> = HashSet::new();
    for (path, model) in models {
        let (provider, id) = (model.provider.as_str(), model.id.as_str());
        let file = path.display();
        if path_name(path.file_stem()) != id {
            problems.push(format!("{file}: model id '{id}' must match the filename"));
        }
        if path_name(path.parent().and_then(Path::file_name)) != provider {
            problems.push(format!(
                "{file}: provider '{provider}' must match the parent directory"
            ));
        }
        if !provider_paths.contains_key(provider) {
            problems.push(format!(
                "{file}: model '{id}' references unknown provider '{provider}'"
            ));
        }
        if let Some(previous) = model_paths.insert((provider, id), path) {
            problems.push(format!(
                "{file}: duplicate model '{provider}/{id}', already defined in {}",
                previous.display()
            ));
        }
        models_by_id.entry(id).or_default().push(model);
        if matches!(model.status, ModelStatus::Active | ModelStatus::Deprecating) {
            live_providers.insert(provider);
        }
    }

    for (path, model) in models {
        let mut model_problems = Vec::new();
        check_lifecycle(model, &models_by_id, &live_providers, &mut model_problems);
        check_model_facts(model, &mut model_problems);
        check_pricing_state(model, &mut model_problems);
        problems.extend(
            model_problems
                .into_iter()
                .map(|problem| format!("{}: {problem}", path.display())),
        );
    }

    let mut sorted_aliases: Vec<_> = aliases.iter().collect();
    sorted_aliases.sort();
    for (alias, target) in sorted_aliases {
        if models_by_id.contains_key(alias.as_str()) {
            problems.push(format!(
                "{ALIASES_FILE}: alias '{alias}' must not shadow a model id"
            ));
        }
        match resolve_unique_model(&models_by_id, target) {
            Err(reason) => problems.push(format!(
                "{ALIASES_FILE}: alias '{alias}' target '{target}' {reason}"
            )),
            Ok(model) if model.status == ModelStatus::Retired => problems.push(format!(
                "{ALIASES_FILE}: alias '{alias}' target '{target}' is a retired model"
            )),
            Ok(model) if alias.ends_with("-latest") && model.status != ModelStatus::Active => {
                problems.push(format!(
                    "{ALIASES_FILE}: latest alias '{alias}' must point to an active model, '{target}' is {}",
                    model.status.as_str()
                ));
            }
            Ok(_) => {}
        }
    }

    if problems.is_empty() {
        return Ok(());
    }
    let total = problems.len();
    problems.truncate(MAX_REPORTED_PROBLEMS);
    bail!(
        "catalog integrity check failed with {total} problem(s), showing {}: {}",
        problems.len(),
        problems.join("; ")
    )
}

/// Resolves an alias target or replacement. Only unqualified ids are accepted, as in the validator
/// and the model schema, and the id must belong to exactly one provider.
fn resolve_unique_model<'a>(
    models_by_id: &HashMap<&str, Vec<&'a Model>>,
    reference: &str,
) -> std::result::Result<&'a Model, String> {
    match models_by_id.get(reference).map(Vec::as_slice) {
        Some([model]) => Ok(*model),
        Some(candidates) => Err(format!(
            "is ambiguous, it matches {}",
            candidates
                .iter()
                .map(|model| format!("{}/{}", model.provider, model.id))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        None if reference.contains('/') => {
            Err("must be an unqualified model id, without a provider prefix".to_string())
        }
        None => Err("does not match any model".to_string()),
    }
}

fn check_lifecycle(
    model: &Model,
    models_by_id: &HashMap<&str, Vec<&Model>>,
    live_providers: &HashSet<&str>,
    problems: &mut Vec<String>,
) {
    let status = model.status.as_str();
    let inactive = matches!(
        model.status,
        ModelStatus::Deprecating | ModelStatus::Deprecated | ModelStatus::Retired
    );
    let replacement = non_empty(&model.replacement);
    if let Some(replacement) = replacement
        && let Err(reason) = resolve_unique_model(models_by_id, replacement)
    {
        problems.push(format!("replacement '{replacement}' {reason}"));
    }
    match &model.replacement_absence {
        Some(_) if !inactive || replacement.is_some() => problems.push(
            "replacement_absence is only allowed on deprecating, deprecated or retired models without a replacement"
                .to_string(),
        ),
        Some(absence) => {
            let discontinued = absence.reason_code == ReplacementAbsenceReason::ProviderDiscontinued;
            if (discontinued
                || absence.reason_code == ReplacementAbsenceReason::NoDirectSuccessor)
                && model.status != ModelStatus::Retired
            {
                problems.push(format!(
                    "this replacement_absence reason is only valid for retired models, status is {status}"
                ));
            }
            if discontinued && live_providers.contains(model.provider.as_str()) {
                problems.push(format!(
                    "replacement_absence says the provider is discontinued, but '{}' still has active or deprecating models",
                    model.provider
                ));
            }
        }
        None if inactive && replacement.is_none() => problems.push(format!(
            "{status} model must define a replacement or replacement_absence"
        )),
        None => {}
    }

    let release = ("release_date", non_empty(&model.release_date));
    let deprecation = ("deprecation_date", non_empty(&model.deprecation_date));
    let sunset = ("sunset_date", non_empty(&model.sunset_date));
    for ((left_name, left), (right_name, right)) in [
        (release, deprecation),
        (deprecation, sunset),
        (release, sunset),
    ] {
        if let (Some(left), Some(right)) = (left, right)
            && left > right
        {
            problems.push(format!(
                "{left_name} '{left}' must be on or before {right_name} '{right}'"
            ));
        }
    }
}

fn check_model_facts(model: &Model, problems: &mut Vec<String>) {
    let parameters = &model.parameters;
    for (left_name, left, right_name, right) in [
        (
            "supported",
            &parameters.supported,
            "rejected",
            &parameters.rejected,
        ),
        (
            "supported",
            &parameters.supported,
            "deprecated_for_this_model",
            &parameters.deprecated_for_this_model,
        ),
        (
            "rejected",
            &parameters.rejected,
            "deprecated_for_this_model",
            &parameters.deprecated_for_this_model,
        ),
    ] {
        for parameter in left.iter().filter(|parameter| right.contains(parameter)) {
            problems.push(format!(
                "parameter '{parameter}' cannot be both {left_name} and {right_name}"
            ));
        }
    }

    let decisions = model.supports_endpoint_family(EndpointFamily::Decisions.as_str());
    let native = model.decision_api.as_ref().is_some_and(|api| api.native);
    if native != decisions {
        problems.push(
            "the 'decisions' endpoint family and decision_api.native must be declared together"
                .to_string(),
        );
    }

    let decision_sources = model
        .decision_api
        .as_ref()
        .and_then(|api| api.sources.as_deref());
    let absence_sources = model
        .replacement_absence
        .as_ref()
        .map(|absence| absence.sources.as_slice());
    for source in model
        .sources
        .iter()
        .chain(decision_sources.unwrap_or_default())
        .chain(absence_sources.unwrap_or_default())
    {
        if !is_http_url(&source.url) {
            problems.push(format!("source '{}' must be an http(s) URL", source.url));
        }
    }
}

/// Contradictions between `pricing_state` and the recorded prices. Detailed offer rules, such as
/// tier overlap and free-offer scope, are enforced by the validator only.
fn check_pricing_state(model: &Model, problems: &mut Vec<String>) {
    let Some(state) = &model.pricing_state else {
        return;
    };
    if *state == PricingState::Free && model.pricing.as_ref().is_some_and(|p| !p.is_free()) {
        problems.push("pricing_state is 'free' but pricing has a non-zero rate".to_string());
    }
    if *state == PricingState::Published
        && model.pricing.is_none()
        && !model.has_published_offer_component()
    {
        problems
            .push("pricing_state is 'published' but no published price is recorded".to_string());
    }
    let contradicts = |component: &PricingState| match state {
        PricingState::Free => {
            !matches!(component, PricingState::Free | PricingState::NotApplicable)
        }
        PricingState::NotApplicable => {
            matches!(component, PricingState::Published | PricingState::Free)
        }
        PricingState::Unknown | PricingState::NotPublished => *component == PricingState::Published,
        PricingState::Published => false,
    };
    if model
        .pricing_offers
        .iter()
        .flatten()
        .flat_map(|offer| &offer.components)
        .any(|component| contradicts(&component.state))
    {
        problems.push("a pricing_offers component state contradicts pricing_state".to_string());
    }
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

fn is_http_url(value: &str) -> bool {
    value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .is_some_and(|rest| rest.contains('.') && !rest.contains(char::is_whitespace))
}

fn path_name(name: Option<&OsStr>) -> &str {
    name.and_then(OsStr::to_str).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{
        Confidence, EndpointFamily, Modalities, ModelParameters, ModelStatus, Pricing,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_provider(id: &str) -> Provider {
        Provider {
            id: id.to_string(),
            display_name: id.to_string(),
            website: "https://example.com".to_string(),
            api_docs: None,
        }
    }

    fn make_model(
        id: &str,
        provider: &str,
        status: ModelStatus,
        pricing: Option<Pricing>,
    ) -> Model {
        Model {
            id: id.to_string(),
            provider: provider.to_string(),
            display_name: id.to_string(),
            status,
            release_date: None,
            deprecation_date: None,
            sunset_date: None,
            replacement: None,
            replacement_absence: None,
            context_window: Some(4096),
            context_window_state: Some(crate::catalog::MetadataState::Known),
            max_output_tokens: Some(1024),
            max_output_tokens_state: Some(crate::catalog::MetadataState::Known),
            modalities: Some(Modalities {
                input: vec!["text".to_string()],
                output: vec!["text".to_string()],
            }),
            modalities_state: Some(crate::catalog::MetadataState::Known),
            capabilities: std::collections::HashMap::new(),
            capabilities_state: Some(crate::catalog::MetadataState::Unknown),
            parameters: ModelParameters {
                supported: vec![],
                rejected: vec![],
                deprecated_for_this_model: vec![],
            },
            parameters_state: Some(crate::catalog::MetadataState::Unknown),
            pricing,
            pricing_state: None,
            unpriced_reason: None,
            pricing_offers: None,
            last_verified: Some("2024-01-01".to_string()),
            confidence: Confidence::Official,
            endpoint_family: EndpointFamily::ChatCompletions,
            supported_endpoint_families: None,
            decision_api: None,
            sources: vec![],
        }
    }

    #[test]
    fn compute_stats_counts_correctly() {
        let providers = vec![make_provider("p1"), make_provider("p2")];
        let models = vec![
            make_model(
                "m1",
                "p1",
                ModelStatus::Active,
                Some(Pricing {
                    currency: "USD".to_string(),
                    input: 1.0,
                    output: 2.0,
                    cached_input: None,
                    batch_input: None,
                    batch_output: None,
                    request_fee: None,
                    search_fee: None,
                    reasoning: None,
                    per_image: None,
                    per_second: None,
                    per_minute: None,
                    per_million_chars: None,
                    per_page: None,
                    input_audio: None,
                    input_image: None,
                    input_video: None,
                    output_audio: None,
                    tiers: None,
                    pricing_notes: None,
                }),
            ),
            make_model(
                "m2",
                "p2",
                ModelStatus::Active,
                Some(Pricing {
                    currency: "USD".to_string(),
                    input: 5.0,
                    output: 10.0,
                    cached_input: None,
                    batch_input: None,
                    batch_output: None,
                    request_fee: None,
                    search_fee: None,
                    reasoning: None,
                    per_image: None,
                    per_second: None,
                    per_minute: None,
                    per_million_chars: None,
                    per_page: None,
                    input_audio: None,
                    input_image: None,
                    input_video: None,
                    output_audio: None,
                    tiers: None,
                    pricing_notes: None,
                }),
            ),
            make_model("m3", "p1", ModelStatus::Deprecated, None),
        ];

        let stats = compute_stats(&models, &providers, OffsetDateTime::now_utc());

        assert_eq!(stats.total_models, 3);
        assert_eq!(stats.total_providers, 2);
        assert_eq!(stats.models_without_pricing, 1);
        assert_eq!(stats.free_models, 0);
        assert_eq!(*stats.models_by_status.get("active").unwrap(), 2);
        assert_eq!(*stats.models_by_status.get("deprecated").unwrap(), 1);
        assert_eq!(*stats.models_by_provider.get("p1").unwrap(), 2);
        assert_eq!(*stats.models_by_provider.get("p2").unwrap(), 1);
        let cheapest = stats.cheapest_input.unwrap();
        assert_eq!(cheapest.model_id, "m1");
        assert_eq!(cheapest.price, 1.0);
        let priciest = stats.most_expensive_input.unwrap();
        assert_eq!(priciest.model_id, "m2");
        assert_eq!(priciest.price, 5.0);
        assert!(!stats.last_updated.is_empty());
    }

    #[test]
    fn load_state_fails_when_required_catalog_paths_are_missing() {
        let data_dir = std::env::temp_dir().join(format!(
            "almanac-missing-catalog-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&data_dir).unwrap();

        let err = match load_state(&data_dir) {
            Ok(_) => panic!("load_state should fail for missing catalog paths"),
            Err(error) => error,
        };

        assert!(err.to_string().contains("required catalog directory"));
        std::fs::remove_dir(&data_dir).unwrap();
    }

    #[test]
    fn missing_legacy_states_are_exposed_as_unknown_or_known_from_values() {
        use crate::catalog::{MetadataState, PricingState};

        let mut model = make_model("m1", "p1", ModelStatus::Active, None);
        model.context_window_state = None;
        model.max_output_tokens = None;
        model.max_output_tokens_state = None;
        model.modalities_state = None;
        model.capabilities.clear();
        model.capabilities_state = None;
        model.parameters = ModelParameters {
            supported: vec![],
            rejected: vec![],
            deprecated_for_this_model: vec![],
        };
        model.parameters_state = None;
        model.pricing_state = None;

        fill_legacy_metadata_states(&mut model);

        assert_eq!(model.context_window_state, Some(MetadataState::Known));
        assert_eq!(model.max_output_tokens_state, Some(MetadataState::Unknown));
        assert_eq!(model.modalities_state, Some(MetadataState::Known));
        assert_eq!(model.capabilities_state, Some(MetadataState::Unknown));
        assert_eq!(model.parameters_state, Some(MetadataState::Unknown));
        assert_eq!(model.pricing_state, Some(PricingState::Unknown));
    }

    #[test]
    fn legacy_zero_pricing_stays_unknown_while_explicit_free_remains_free() {
        use crate::catalog::PricingState;

        let zero_pricing = || Pricing {
            currency: "USD".to_string(),
            input: 0.0,
            output: 0.0,
            cached_input: None,
            batch_input: None,
            batch_output: None,
            request_fee: None,
            search_fee: None,
            reasoning: None,
            per_image: None,
            per_second: None,
            per_minute: None,
            per_million_chars: None,
            per_page: None,
            input_audio: None,
            input_image: None,
            input_video: None,
            output_audio: None,
            tiers: None,
            pricing_notes: None,
        };

        let mut legacy = make_model(
            "legacy-zero",
            "p1",
            ModelStatus::Active,
            Some(zero_pricing()),
        );
        legacy.pricing_state = None;
        fill_legacy_metadata_states(&mut legacy);

        assert_eq!(legacy.pricing_state, Some(PricingState::Unknown));
        assert!(!legacy.is_known_free());
        assert!(!legacy.is_known_paid());
        assert!(legacy.pricing_is_missing());

        let mut verified_free = make_model(
            "verified-free",
            "p1",
            ModelStatus::Active,
            Some(zero_pricing()),
        );
        verified_free.pricing_state = Some(PricingState::Free);
        assert!(verified_free.is_known_free());
        assert!(!verified_free.pricing_is_missing());

        let stats = compute_stats(
            &[legacy, verified_free],
            &[make_provider("p1")],
            OffsetDateTime::now_utc(),
        );
        assert_eq!(stats.free_models, 1);
        assert_eq!(stats.models_without_pricing, 1);
    }
}

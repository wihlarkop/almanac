//! `catalog-diff`: a read-only, deterministic report of catalog changes between Git revisions.
//!
//! Git history is the only store. Only catalog files that Git reports as changed are read,
//! parsed as generic YAML values and compared by identity (provider, `provider/model`, alias),
//! so no second copy of the catalog model types is needed. The report does not compute the
//! server's catalog revision; revisions are identified by commit.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use almanac_scraper::catalog_validate::parse_yaml_str;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;

const USAGE: &str = "usage: validate catalog-diff --from <git-ref> [--to <git-ref> | --worktree] \
                     [--format markdown|json]";
const CATALOG_PATHS: [&str; 3] = ["providers", "models", "aliases.yaml"];

struct Options {
    from: String,
    /// `None` compares against the working tree.
    to: Option<String>,
    json: bool,
}

fn parse_options(args: &[String]) -> Result<Options> {
    let mut from = None;
    let mut to = None;
    let mut format = None;
    let mut worktree = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--from" => &mut from,
            "--to" => &mut to,
            "--format" => &mut format,
            "--worktree" => {
                worktree = true;
                continue;
            }
            other => bail!("unknown catalog-diff argument '{other}'\n{USAGE}"),
        };
        let value = args
            .next()
            .ok_or_else(|| anyhow!("{arg} requires a value\n{USAGE}"))?;
        if slot.replace(value.clone()).is_some() {
            bail!("{arg} was given more than once\n{USAGE}");
        }
    }

    if worktree && to.is_some() {
        bail!("--to and --worktree are mutually exclusive\n{USAGE}");
    }
    let json = match format.as_deref() {
        None | Some("markdown") => false,
        Some("json") => true,
        Some(other) => bail!("unknown format '{other}'\n{USAGE}"),
    };
    Ok(Options {
        from: from.ok_or_else(|| anyhow!("--from is required\n{USAGE}"))?,
        to: (!worktree).then(|| to.unwrap_or_else(|| "HEAD".to_string())),
        json,
    })
}

// --- Git access (fixed arguments, no shell) ---

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .context("running git (is it installed and on PATH?)")?;
    if !output.status.success() {
        bail!(
            "git {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

/// Resolve a user-supplied ref to a commit id. Later Git calls only receive the commit id.
fn resolve_commit(root: &Path, reference: &str) -> Result<String> {
    let safe = !reference.is_empty()
        && reference.len() <= 200
        && !reference.starts_with(['-', '^'])
        && !reference.contains("..")
        && reference
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-~^".contains(c));
    if !safe {
        bail!("unsupported git ref '{reference}': use a tag, branch, commit id, HEAD~N or HEAD^");
    }
    let spec = format!("{reference}^{{commit}}");
    let stdout = git(root, &["rev-parse", "--verify", "--quiet", &spec]).with_context(|| {
        format!("'{reference}' does not name a commit in this repository (is it fetched?)")
    })?;
    Ok(String::from_utf8(stdout)?.trim().to_string())
}

fn nul_fields(bytes: &[u8]) -> Result<Vec<&str>> {
    std::str::from_utf8(bytes)
        .context("git returned a non-UTF-8 path")
        .map(|text| text.split('\0').filter(|field| !field.is_empty()).collect())
}

/// Changed catalog paths, mapped to whether each exists on the `(from, to)` side.
fn changed_paths(
    root: &Path,
    from: &str,
    to: Option<&str>,
) -> Result<BTreeMap<String, (bool, bool)>> {
    let mut args = vec![
        "diff",
        "--name-status",
        "--no-renames",
        "--no-ext-diff",
        "-z",
        from,
    ];
    args.extend(to);
    args.push("--");
    args.extend(CATALOG_PATHS);

    let mut paths = BTreeMap::new();
    let stdout = git(root, &args)?;
    for entry in nul_fields(&stdout)?.chunks(2) {
        let &[status, path] = entry else {
            bail!("unexpected `git diff --name-status` output");
        };
        let sides = match status {
            "A" => (false, true),
            "D" => (true, false),
            "M" | "T" => (true, true),
            other => bail!("unsupported git status '{other}' for {path}; resolve it first"),
        };
        paths.insert(path.to_string(), sides);
    }

    // `git diff <commit>` does not list untracked files, which are part of the working tree.
    if to.is_none() {
        let mut args = vec!["ls-files", "--others", "--exclude-standard", "-z", "--"];
        args.extend(CATALOG_PATHS);
        let stdout = git(root, &args)?;
        for path in nul_fields(&stdout)? {
            paths.entry(path.to_string()).or_insert((false, true)).1 = true;
        }
    }
    Ok(paths)
}

// --- Catalog sides ---

enum FileKind {
    Creator,
    Model,
    Aliases,
}

/// Selects `providers/*.yaml`, `models/**/*.yaml` and `aliases.yaml`. The server accepts model files at
/// `models/<provider>/<id>.yaml` only.
fn file_kind(path: &str) -> Option<FileKind> {
    if path == "aliases.yaml" {
        return Some(FileKind::Aliases);
    }
    if !path.ends_with(".yaml") {
        return None;
    }
    if path.starts_with("models/") {
        return Some(FileKind::Model);
    }
    path.strip_prefix("providers/")
        .filter(|name| !name.contains('/'))
        .map(|_| FileKind::Creator)
}

#[derive(Default)]
struct Side {
    creators: BTreeMap<String, Value>,
    models: BTreeMap<String, Value>,
    aliases: BTreeMap<String, Value>,
}

impl Side {
    fn add(&mut self, kind: &FileKind, label: &str, raw: &str) -> Result<()> {
        let value = normalize_numbers(parse_yaml_str(raw, label)?);
        let text = |key: &str| {
            value[key]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| anyhow!("{label}: missing string field '{key}'"))
        };
        let (map, id) = match kind {
            FileKind::Creator => (&mut self.creators, text("id")?),
            FileKind::Model => (
                &mut self.models,
                format!("{}/{}", text("provider")?, text("id")?),
            ),
            FileKind::Aliases => {
                match &value["aliases"] {
                    Value::Object(aliases) => self.aliases.extend(
                        aliases
                            .iter()
                            .map(|(alias, target)| (alias.clone(), target.clone())),
                    ),
                    Value::Null => {}
                    _ => bail!("{label}: 'aliases' is not a mapping"),
                }
                return Ok(());
            }
        };
        if map.insert(id.clone(), value).is_some() {
            bail!("{label}: duplicate catalog identity '{id}'");
        }
        Ok(())
    }
}

/// Treat `3` and `3.0` as the same fact.
fn normalize_numbers(value: Value) -> Value {
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 1e15 => {
                Value::from(float as i64)
            }
            _ => Value::Number(number),
        },
        Value::Array(items) => Value::Array(items.into_iter().map(normalize_numbers).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key, normalize_numbers(value)))
                .collect(),
        ),
        other => other,
    }
}

/// Read `<commit>:<path>` blobs, in order, through a single `git cat-file --batch` process.
fn read_blobs(root: &Path, specs: &[String]) -> Result<Vec<String>> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(spec) = specs.iter().find(|spec| spec.contains('\n')) {
        bail!("unsupported line break in catalog path {spec:?}");
    }
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running git cat-file")?;
    let mut stdin = child
        .stdin
        .take()
        .context("git cat-file stdin is unavailable")?;
    let request = specs.join("\n") + "\n";
    // Write from another thread: Git stops reading requests while its output pipe is full.
    let writer = std::thread::spawn(move || stdin.write_all(request.as_bytes()));
    let output = child
        .wait_with_output()
        .context("reading git cat-file output")?;
    let written = writer
        .join()
        .map_err(|_| anyhow!("git cat-file writer thread panicked"))?;
    if !output.status.success() {
        bail!("git cat-file --batch failed ({})", output.status);
    }
    written.context("sending requests to git cat-file")?;

    // Each reply is `<oid> blob <size>\n<content>\n`, or `<spec> missing\n`.
    let mut rest = output.stdout.as_slice();
    let mut blobs = Vec::with_capacity(specs.len());
    for spec in specs {
        let header_end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .with_context(|| format!("git returned no data for {spec}"))?;
        let header = String::from_utf8_lossy(&rest[..header_end]);
        let mut fields = header.rsplit(' ');
        let size = fields.next().and_then(|size| size.parse::<usize>().ok());
        let (Some(size), Some("blob")) = (size, fields.next()) else {
            bail!("cannot read {spec}: {header}");
        };
        let content_end = header_end + 1 + size;
        let content = rest
            .get(header_end + 1..content_end)
            .with_context(|| format!("git returned truncated data for {spec}"))?;
        blobs.push(
            String::from_utf8(content.to_vec()).with_context(|| format!("{spec} is not UTF-8"))?,
        );
        rest = rest.get(content_end + 1..).unwrap_or_default();
    }
    Ok(blobs)
}

fn load_sides(root: &Path, from: &str, to: Option<&str>) -> Result<(Side, Side)> {
    let files: Vec<_> = changed_paths(root, from, to)?
        .into_iter()
        .filter_map(|(path, sides)| file_kind(&path).map(|kind| (path, kind, sides)))
        .collect();
    let mut specs = Vec::new();
    for (path, _, (in_from, in_to)) in &files {
        if *in_from {
            specs.push(format!("{from}:{path}"));
        }
        if let Some(commit) = to.filter(|_| *in_to) {
            specs.push(format!("{commit}:{path}"));
        }
    }
    // Consumed below in the same order as the requests above.
    let mut blobs = read_blobs(root, &specs)?.into_iter();
    let mut next_blob = || blobs.next().context("git returned too few blobs");

    let mut old = Side::default();
    let mut new = Side::default();
    for (path, kind, (in_from, in_to)) in files {
        if in_from {
            old.add(&kind, &format!("{from}:{path}"), &next_blob()?)?;
        }
        if in_to {
            let raw = match to {
                Some(_) => next_blob()?,
                None => std::fs::read_to_string(root.join(&path))
                    .with_context(|| format!("reading {path}"))?,
            };
            new.add(&kind, &path, &raw)?;
        }
    }
    Ok((old, new))
}

// --- Comparison ---

#[derive(Serialize)]
struct Revision {
    #[serde(rename = "ref")]
    reference: String,
    /// `null` for the working tree.
    commit: Option<String>,
}

#[derive(Serialize)]
struct Entry {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
}

/// An omitted `old` or `new` means the field is absent, which differs from an explicit `null`.
#[derive(Serialize)]
struct FieldChange {
    field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    old: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new: Option<Value>,
}

#[derive(Serialize)]
struct Modified {
    id: String,
    changes: Vec<FieldChange>,
}

#[derive(Serialize)]
struct AliasChange {
    alias: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    old: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new: Option<Value>,
}

#[derive(Serialize)]
struct Report {
    from: Revision,
    to: Revision,
    new_creators: Vec<Entry>,
    removed_creators: Vec<Entry>,
    creator_changes: Vec<Modified>,
    new_models: Vec<Entry>,
    removed_models: Vec<Entry>,
    lifecycle_changes: Vec<Modified>,
    pricing_changes: Vec<Modified>,
    metadata_changes: Vec<Modified>,
    verification_changes: Vec<Modified>,
    alias_additions: Vec<AliasChange>,
    alias_removals: Vec<AliasChange>,
    alias_retargets: Vec<AliasChange>,
}

/// Entries present only in `side` relative to `other`.
fn only_in(side: &BTreeMap<String, Value>, other: &BTreeMap<String, Value>) -> Vec<Entry> {
    side.iter()
        .filter(|(id, _)| !other.contains_key(*id))
        .map(|(id, value)| Entry {
            id: id.clone(),
            display_name: value["display_name"].as_str().map(str::to_string),
            status: value["status"].as_str().map(str::to_string),
        })
        .collect()
}

fn field_changes(
    field: &str,
    old: Option<&Value>,
    new: Option<&Value>,
    changes: &mut Vec<FieldChange>,
) {
    if old == new {
        return;
    }
    if let (Some(Value::Object(old)), Some(Value::Object(new))) = (old, new) {
        for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
            let path = if field.is_empty() {
                key.clone()
            } else {
                format!("{field}.{key}")
            };
            field_changes(&path, old.get(key), new.get(key), changes);
        }
        return;
    }
    changes.push(FieldChange {
        field: field.to_string(),
        old: old.cloned(),
        new: new.cloned(),
    });
}

fn modified(old: &BTreeMap<String, Value>, new: &BTreeMap<String, Value>) -> Vec<Modified> {
    old.iter()
        .filter_map(|(id, before)| {
            let mut changes = Vec::new();
            field_changes("", Some(before), Some(new.get(id)?), &mut changes);
            (!changes.is_empty()).then(|| Modified {
                id: id.clone(),
                changes,
            })
        })
        .collect()
}

fn build_report(from: Revision, to: Revision, old: &Side, new: &Side) -> Report {
    let mut lifecycle_changes = Vec::new();
    let mut pricing_changes = Vec::new();
    let mut metadata_changes = Vec::new();
    let mut verification_changes = Vec::new();

    for model in modified(&old.models, &new.models) {
        let mut lifecycle = Vec::new();
        let mut pricing = Vec::new();
        let mut metadata = Vec::new();
        let mut verification = Vec::new();
        for change in model.changes {
            let top_level = change.field.split('.').next().unwrap_or_default();
            match top_level {
                "status"
                | "deprecation_date"
                | "sunset_date"
                | "replacement"
                | "replacement_absence" => lifecycle.push(change),
                "pricing" | "pricing_state" | "pricing_offers" | "unpriced_reason" => {
                    pricing.push(change);
                }
                "last_verified" | "sources" | "confidence" => verification.push(change),
                _ => metadata.push(change),
            }
        }
        for (changes, section) in [
            (lifecycle, &mut lifecycle_changes),
            (pricing, &mut pricing_changes),
            (metadata, &mut metadata_changes),
            (verification, &mut verification_changes),
        ] {
            if !changes.is_empty() {
                section.push(Modified {
                    id: model.id.clone(),
                    changes,
                });
            }
        }
    }

    let mut alias_additions = Vec::new();
    let mut alias_removals = Vec::new();
    let mut alias_retargets = Vec::new();
    for alias in old
        .aliases
        .keys()
        .chain(new.aliases.keys())
        .collect::<BTreeSet<_>>()
    {
        let change = AliasChange {
            alias: alias.clone(),
            old: old.aliases.get(alias).cloned(),
            new: new.aliases.get(alias).cloned(),
        };
        if change.old.is_none() {
            alias_additions.push(change);
        } else if change.new.is_none() {
            alias_removals.push(change);
        } else if change.old != change.new {
            alias_retargets.push(change);
        }
    }

    Report {
        from,
        to,
        new_creators: only_in(&new.creators, &old.creators),
        removed_creators: only_in(&old.creators, &new.creators),
        creator_changes: modified(&old.creators, &new.creators),
        new_models: only_in(&new.models, &old.models),
        removed_models: only_in(&old.models, &new.models),
        lifecycle_changes,
        pricing_changes,
        metadata_changes,
        verification_changes,
        alias_additions,
        alias_removals,
        alias_retargets,
    }
}

// --- Markdown ---

/// Catalog text is always rendered as a code span so it cannot inject Markdown or mentions.
fn code(text: &str) -> String {
    let text = text.replace(['\r', '\n'], " ");
    // The fence must be longer than any backtick run in the text, or the text could close it.
    let longest_run = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    if longest_run == 0 {
        return format!("`{text}`");
    }
    let fence = "`".repeat(longest_run + 1);
    format!("{fence} {text} {fence}")
}

fn value_code(value: Option<&Value>) -> String {
    match value {
        None => "(absent)".to_string(),
        Some(Value::String(text)) => code(text),
        Some(other) => code(&other.to_string()),
    }
}

fn entry_lines(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            let mut line = format!("- {}", code(&entry.id));
            if let Some(name) = &entry.display_name {
                let _ = write!(line, ", {}", code(name));
            }
            if let Some(status) = &entry.status {
                let _ = write!(line, ", status {}", code(status));
            }
            line
        })
        .collect()
}

fn modified_lines(items: &[Modified]) -> Vec<String> {
    items
        .iter()
        .flat_map(|item| {
            std::iter::once(format!("- {}", code(&item.id))).chain(item.changes.iter().map(
                |change| {
                    format!(
                        "  - {}: {} -> {}",
                        code(&change.field),
                        value_code(change.old.as_ref()),
                        value_code(change.new.as_ref())
                    )
                },
            ))
        })
        .collect()
}

fn alias_lines(changes: &[AliasChange]) -> Vec<String> {
    changes
        .iter()
        .map(|change| {
            let alias = code(&change.alias);
            match (&change.old, &change.new) {
                (Some(old), Some(new)) => format!(
                    "- {alias}: {} -> {}",
                    value_code(Some(old)),
                    value_code(Some(new))
                ),
                (old, new) => format!(
                    "- {alias}, target {}",
                    value_code(new.as_ref().or(old.as_ref()))
                ),
            }
        })
        .collect()
}

fn render_markdown(report: &Report) -> String {
    let revision = |revision: &Revision| match &revision.commit {
        Some(commit) => format!("{} ({})", code(&revision.reference), code(commit)),
        None => "working tree (includes uncommitted and untracked files)".to_string(),
    };
    let mut out = format!(
        "# Catalog changes\n\n- From: {}\n- To: {}\n",
        revision(&report.from),
        revision(&report.to)
    );

    // (title, number of changed records, rendered lines)
    let sections = [
        (
            "New creators",
            report.new_creators.len(),
            entry_lines(&report.new_creators),
        ),
        (
            "Removed creators",
            report.removed_creators.len(),
            entry_lines(&report.removed_creators),
        ),
        (
            "Creator metadata changes",
            report.creator_changes.len(),
            modified_lines(&report.creator_changes),
        ),
        (
            "New models",
            report.new_models.len(),
            entry_lines(&report.new_models),
        ),
        (
            "Removed models",
            report.removed_models.len(),
            entry_lines(&report.removed_models),
        ),
        (
            "Lifecycle and replacement changes",
            report.lifecycle_changes.len(),
            modified_lines(&report.lifecycle_changes),
        ),
        (
            "Pricing changes",
            report.pricing_changes.len(),
            modified_lines(&report.pricing_changes),
        ),
        (
            "Model metadata changes",
            report.metadata_changes.len(),
            modified_lines(&report.metadata_changes),
        ),
        (
            "Verification and source changes",
            report.verification_changes.len(),
            modified_lines(&report.verification_changes),
        ),
        (
            "Alias additions",
            report.alias_additions.len(),
            alias_lines(&report.alias_additions),
        ),
        (
            "Alias removals",
            report.alias_removals.len(),
            alias_lines(&report.alias_removals),
        ),
        (
            "Alias retargets",
            report.alias_retargets.len(),
            alias_lines(&report.alias_retargets),
        ),
    ];

    if sections.iter().all(|(_, count, _)| *count == 0) {
        out.push_str("\nNo catalog changes.\n");
        return out;
    }

    out.push_str("\n## Summary\n\n");
    for (title, count, _) in &sections {
        let _ = writeln!(out, "- {title}: {count}");
    }
    for (title, count, lines) in &sections {
        if *count > 0 {
            let _ = write!(out, "\n## {title}\n\n{}\n", lines.join("\n"));
        }
    }
    out
}

/// Entry point for `validate catalog-diff`. Exits successfully whether or not changes exist.
pub fn run(root: &Path, args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    let from_commit = resolve_commit(root, &options.from)?;
    let to_commit = options
        .to
        .as_deref()
        .map(|reference| resolve_commit(root, reference))
        .transpose()?;
    let (old, new) = load_sides(root, &from_commit, to_commit.as_deref())?;

    let report = build_report(
        Revision {
            reference: options.from,
            commit: Some(from_commit),
        },
        Revision {
            reference: options.to.unwrap_or_else(|| "worktree".to_string()),
            commit: to_commit,
        },
        &old,
        &new,
    );
    let rendered = if options.json {
        format!("{}\n", serde_json::to_string_pretty(&report)?)
    } else {
        render_markdown(&report)
    };
    std::io::stdout()
        .write_all(rendered.as_bytes())
        .context("writing catalog-diff report")
}

# Catalog changes and releases

How a maintainer inspects what changed in the catalog and prepares a versioned release by hand. Git history is the record of catalog revisions. Nothing here is scheduled or automated, and nothing publishes a release unless a maintainer pushes a `v*` tag.

The Wave 7 batch that added this document publishes no release and creates no tag.

## Compare two catalog revisions

```bash
cargo run -q -p almanac-validator -- catalog-diff --from <git-ref> [--to <git-ref> | --worktree] [--format markdown|json]
```

| Argument | Meaning |
|---|---|
| `--from <git-ref>` | Required. The older revision, usually the previous release tag. |
| `--to <git-ref>` | The newer revision. Defaults to `HEAD`. |
| `--worktree` | Compare against the files on disk, including uncommitted and untracked files. Cannot be combined with `--to`. |
| `--format` | `markdown` (default) or `json`. |

A ref may be a tag, branch, commit id, `HEAD~N` or `HEAD^`. For names with other characters, such as `@`, `+` or `#`, use the commit id. It must already exist locally, so run `git fetch --tags` first. A shallow clone may not contain the older commit.

Examples:

```bash
# What would the next release contain, compared with the last tag
cargo run -q -p almanac-validator -- catalog-diff --from v0.27.0 > catalog-changes.md

# Review uncommitted catalog edits before opening a pull request
cargo run -q -p almanac-validator -- catalog-diff --from origin/main --worktree
```

The command only reads. It runs `git` with fixed arguments and writes the report to standard output. It exits successfully whether or not there are changes, and fails on an unknown ref or an unreadable catalog file. It does not validate the catalog, so run `cargo run -p almanac-validator` separately.

### What the report covers

It reads `providers/*.yaml`, `models/**/*.yaml` and `aliases.yaml`. Entries are matched by provider id, `provider/model` and alias name, so a model moved to another provider appears as one removal and one addition.

| Section | Fields |
|---|---|
| New, removed and changed creators | Provider files |
| New and removed models | Whole model entries |
| Lifecycle and replacement changes | `status`, `deprecation_date`, `sunset_date`, `replacement`, `replacement_absence` |
| Pricing changes | `pricing`, `pricing_state`, `pricing_offers`, `unpriced_reason` |
| Model metadata changes | Every other model field |
| Verification and source changes | `last_verified`, `sources`, `confidence` |
| Alias additions, removals and retargets | `aliases.yaml` |

Nested fields are shown as paths such as `pricing.input`. Lists are compared and printed whole. `(absent)` means the field is not in the file, which is different from an explicit `null`. Neither means zero, free or false.

A change under "Verification and source changes" shows that the verification record was edited. It does not prove that a value was corrected or that the source is still current. Check the linked sources before describing something as a verified correction.

The report compares YAML as written. It does not apply the defaults or catalog scoping that the server applies when loading.

## Release revision and server catalog revision

The report identifies revisions by Git ref and commit id. It does not compute the server's catalog revision.

A running server reports its own identity at `GET /api/v1/catalog/version`: `catalog_revision`, `generation`, `server_version`, `api_version` and `loaded_at`.

- `catalog_revision` is a content hash computed by the server from the catalog it loaded. Catalog scoping changes what is loaded, so a scoped deployment can report a different value from an unscoped one at the same commit.
- `generation` is opaque and local to one process. It changes on restart and on every successful reload.
- `server_version` is the workspace version the binary was built with. It does not change when only catalog files change.

To connect a release to a catalog revision, record the `catalog_revision` reported by a server that loaded that release, next to the tag and commit id.

## Prepare a release

1. Get owner approval for the release. Preparing notes does not authorize a tag.
2. Update `main` and fetch tags. Pick the previous release tag as the starting point, for example with `git tag --sort=-version:refname`.
3. Run `catalog-diff --from <previous-tag>` and review every section. Pay attention to removed models, removed or retargeted aliases, and pricing changes, because API consumers depend on them.
4. In a pull request, move the relevant entries from `Unreleased` in [CHANGELOG.md](../../CHANGELOG.md) under a new `## [X.Y.Z] - YYYY-MM-DD` heading, leaving an empty `Unreleased` heading. Summarize the report under a `### Catalog` subsection. Do not paste an unreviewed report.
5. Change the version only for a software release. Set `version` under `[workspace.package]` in `Cargo.toml` and let Cargo update `Cargo.lock`. Follow the versioning policy at the end of the changelog.
6. Merge through the normal review process and confirm the existing checks pass on the merge commit.

Merging catalog changes to `main` does not need a version bump or a tag. The commit id identifies that catalog revision.

A `v*` tag is always a full release, even if only catalog files changed. Under the versioning policy, data corrections and new model entries are a patch release, so bump the version before tagging such a release.

## Create the tag

Only with explicit owner approval, on the reviewed merge commit:

```bash
git tag -a vX.Y.Z <merge-commit-id> -m "vX.Y.Z"
git push origin vX.Y.Z
```

Pushing the tag starts [release.yml](../../.github/workflows/release.yml), which:

1. creates a GitHub Release with GitHub's generated notes,
2. builds and pushes the Docker image to `ghcr.io` as `latest` and `vX.Y.Z`,
3. triggers the Render deploy hook.

Pushing the tag therefore publishes and deploys. The workflow has no other trigger. It does not read `CHANGELOG.md` or check that the tag matches the `Cargo.toml` version, so check both before pushing. To add the curated summary, edit the GitHub Release text afterwards.

For reverting a bad catalog, see [catalog-rollback.md](catalog-rollback.md).

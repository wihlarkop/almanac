# almanac-scraper

Discovers AI model metadata from official provider sources, collects typed per-field provenance and pricing observations, reconciles drift against the local catalog, and produces auditable review queues and isolated candidate staging runs.

**Important:** `almanac-scraper` never writes directly to `models/`, `providers/`, or `aliases.yaml`, never auto-publishes commits or PRs, and never treats scrape timestamps or HTTP errors as verification or retirement evidence.

For the step by step maintainer workflow (running, reading receipts, reviewing candidates, and turning them into a normal pull request), see the [manual scraper guide](../docs/operations/manual-scraper.md).

For the full Wave 2 architecture, issue traceability, and PR #49 / `almanac-web` PR #34 contract reconciliation, see [Wave 2 Scraper v2 Architecture & Contract](../docs/contracts/wave2-scraper-v2.md).

## Quick Start

```bash
# Write outputs outside the repository. Untracked files inside it make the Git tree dirty,
# which invalidates the pinned base of a staging run.

# 1. Dry-run discovery across all registered providers (default; writes nothing to catalog)
cargo run -p almanac-scraper -- --provider all --root . --report-json ../almanac-reports/scraper-report.json

# 2. Dry-run discovery for a single provider with review queue and conditional HTTP cache
cargo run -p almanac-scraper -- \
  --provider anthropic \
  --root . \
  --cache-dir ../almanac-scraper-cache \
  --report-json ../almanac-reports/scraper-report.json \
  --review-json ../almanac-reports/review-queue.json \
  --review-summary ../almanac-reports/review-summary.md

# 3. Isolated review-only candidate staging outside the catalog repo root
cargo run -p almanac-scraper -- \
  --provider google \
  --root . \
  --stage-dir ../almanac-staging \
  --run-id google-review-01

# 4. Validate the catalog directly before or after human-reviewed changes
cargo run -p almanac-validator
```

## Wave 2 CLI Behavior

### Discovery, Reporting, and Staging Flags

- `-p, --provider <PROVIDER>` (default: `all`) — Registered provider ID or `all`. Runs providers with bounded concurrency and per-provider isolation.
- `--concurrency <N>` (default: `6`, clamped `1..=16`) — Maximum number of concurrent provider scrapes when running `--provider all`, coordinated with per-origin throttling (`SharedOriginLimiter`).
- `-r, --root <ROOT>` (default: `.`) — Path to the Almanac catalog repository root. Never modified by the scraper.
- `-w, --write` — **Disabled (fail-closed).** Direct writes into `models/` are rejected immediately with exit code `2` before catalog or network access. Use `--stage-dir <PATH>` for isolated review-only candidate staging.
- `--report-json <PATH>` — Write a machine-readable `Report` JSON file (`schema_version: 1`, `source_coverage: "unverified"`, per-provider `disposition`, `registration`, legacy `receipt`, plus optional v2 fields `run_id`, `run_status`, `readiness`, `review_counts_by_category`, `staging_run_dir`, `staged_candidates`, `multi_source_receipt`, and `adapter_availability`).
- `--stage-dir <PATH>` — Enable isolated review-only candidate staging under `<PATH>/run-<run_id>` (must reside outside `--root`). Stages only `CreateNewModel` candidates, writes `candidate-manifest.json`, runs `validate_staged_candidate_tree` and `validate_staged_manifest`, and writes auxiliary `scraper-report.json`, `review-queue.json`, and `review-summary.md` under `<PATH>/.reports/<run_id>/`. Never modifies `--root`.
- `--cache-dir <PATH>` — Optional bounded on-disk conditional HTTP cache directory (`BoundedDiskConditionalCache`), storing only ETag/Last-Modified validators, response bodies, SHA-256 digests, and timestamps (never request headers or credentials).
- `--review-json <PATH>` — Write a deterministic `ReviewQueueReport` JSON artifact (`schema_version: 1`), even when discovery is partial or fails.
- `--review-summary <PATH>` — Write a deterministic human-readable Markdown summary (`ReviewQueueReport::render_human_summary()`), even when discovery is partial or fails.
- `--run-id <ID>` — Optional explicit run identifier for staging and review artifacts (default: sanitized UTC timestamp + process ID). With `--stage-dir`, an ID that already has a report directory is refused with exit code `2`, even after the run was discarded.

### Offline Staging Inspection, Validation, and Cleanup

The following flags operate offline on existing staging directories and are **mutually exclusive** with one another and cannot be combined with `--stage-dir` or `--cache-dir` (invalid combinations exit with code `2`):

- `--inspect-staging <STAGE_PARENT>` — Inspect run directories under `<STAGE_PARENT>` (`staging_orchestrator::inspect_staging_parent`) to surface incomplete runs, manifest presence, staged file counts, and isolation anomalies without modifying `--root` or staging files.
- `--validate-staging <RUN_DIR>` — Re-verify an existing isolated `run-<run_id>` directory (`CandidateManifest::load_and_verify_against_staging` + `staging_orchestrator::validate_staged_manifest`) against `--root` and print `ValidateStagingOutput` JSON.
- `--discard-staging <RUN_DIR>` — Safely remove a single isolated staging run directory after isolation and symlink/reparse verification (`staging_orchestrator::discard_staging_run`).

### Exit Codes

| Exit Code | Meaning |
|---|---|
| `0` | Success: dry-run or staged discovery completed cleanly (`no_change` / `candidates` ready for human review), dry-run provider is `unregistered` (without `--stage-dir`), or offline `--inspect-staging` / `--validate-staging` / `--discard-staging` succeeded. |
| `2` | Invalid CLI arguments, `--write` rejected, mutually exclusive staging flags combined, unknown `--provider`, invalid `--run-id`, or `--cache-dir` initialization failure. |
| `3` | Provider discovery ended `failed`, `blocked`, `partial`, `cancelled`, `unsupported`, `unverified`, or `not_run`. Cancellation (Ctrl+C) also exits with `3` when it arrives during staging, and always leaves the staged manifest incomplete and `not_eligible`. Requested `--report-json`, `--review-json`, and `--review-summary` outputs are still flushed before exiting. |
| `4` | Catalog snapshot loading failed, staging/manifest reconciliation failed, or assembled candidate catalog validation returned `NotEligible` (including `--stage-dir` with an `unregistered` provider, which fails closed due to empty source receipts). Partial staging artifacts and reports are preserved for review. |

## Provider Coverage & Proof-Adapter Status

Catalog counts in `providers/` and `models/` stand at **90 provider YAMLs** and **1,232 model YAMLs** (`scraper/providers.json`; see [Wave 4 Provider Coverage & Ownership Audit](../docs/audits/w4-provider-coverage-and-ownership.md)). Coverage registrations do **not** imply live extraction success, API availability, or current freshness:

| Tier | Count | Details | Live Status |
|---|---|---|---|
| **Proof `ProviderSourceAdapter`s (wired in registry)** | 10 | `anthropic` (`AnthropicDocsAdapter`), `google` (`GoogleGeminiDocsAdapter`), `mistral` (`MistralDocsAdapter`), `cartesia` (`ChangelogFeedAdapter::cartesia()`), `typesafe` (`TypeSafePublicApiAdapter`), `hume` (`HumeAudioDecisionsAdapter`), `inception` (`InceptionDocsAdapter`), `sarvam` (`SarvamDocsAdapter`), `deepgram` (`DeepgramPricingAdapter`), `recraft` (`RecraftDocsAdapter`) | Post-repair live run `NOT RUN — SOURCE REVIEW PENDING` |
| **Custom legacy registrations (`LegacySpiderAdapter`)** | 72 | Provider-specific spiders in `scraper/src/spiders/` (plus 10 providers above also carrying legacy entries = `82` total in `CUSTOM_PROVIDER_IDS`) | Post-repair live run `NOT RUN — SOURCE REVIEW PENDING` |
| **Generic legacy registrations (`SIMPLE_PROVIDERS`)** | 0 | All runnable generic entries either promoted (`yi`) or moved to unregistered (`inflection`) | `—` |
| **Unregistered providers** | 8 | `haiper`, `inflection`, `lmnt`, `pixverse`, `playht`, `reve`, `suno`, `udio` (`DISCONTINUED`, `BLOCKED`, or `UNSUPPORTED`) | `unregistered` |

## Fail-Closed Candidate, Evidence, and Review Semantics

1. **No fabricated defaults (BE-02 / BE-22):** Candidate YAML generated by `scraper/src/writer.rs` sets missing numeric limits to `null` with `*_state: unknown`, leaves `pricing: null` and `pricing_state: unknown` (never `0.0`), sets `status: unknown`, `endpoint_family: unknown`, `confidence: unknown` (never `scraped`), and `last_verified: null` (scrape retrieval time is never promoted to verification time).
2. **Typed observations & field evidence (BE-18 / BE-19):** Multi-source adapters emit `ModelObservationBundle` records with three-valued `FieldState<T>` (`known` / `unknown` / `not_applicable`) and bounded `raw_excerpt` (max 256 bytes). Newly scraped `FieldEvidence` always starts with `verification_status: UnverifiedCandidate` and `verified_at: None`.
3. **Deterministic conflict & review queue (BE-19):** `reconcile_observations` protects verified catalog fields from unverified overwrites, treats `403`/`429`/network errors/empty pages as source health issues (`SourceStale` / `Unverified`) rather than model retirements, and emits `ReviewQueueReport` entries across 10 categories (`new_provider`, `new_model`, `new_alias`, `model_changed`, `pricing_drift`, `lifecycle_changed`, `source_stale`, `unverified`, `unsupported`, `conflict`). `quality_metrics` (`precision`, `recall`, `freshness`) is explicitly marked `Unavailable` unless backed by an independently verified benchmark.
4. **Canonical pricing contract (BE-10):** `scraper/src/pricing_contract.rs` models exact decimal rates (`ExactDecimal`), billing meters, directions, modalities, ISO-4217 / credit denominations, and seller-scoped `PricingOffer`s. Incompatible units, currencies, credits, or ambiguous tiers are never coerced or cross-compared.

## Manual-Only Operation

- **Direct catalog writes (`--write`):** Disabled fail-closed.
- **Git commits, pushes, and pull requests:** Never created by the scraper. `staging_orchestrator` stops at `PublicationReadinessDecision::ReadyForHumanReview`, and a maintainer opens a normal pull request.
- **Workflow:** [`.github/workflows/scraper.yml`](../.github/workflows/scraper.yml) is manual `workflow_dispatch` only with `permissions: contents: read`, runs dry-run discovery (`--report-json`, `--review-json`, `--review-summary`), and uploads review artifacts without modifying the catalog.
- **Browser / Kumo automation:** Disabled and deferred pending a separate transport and security contract decision. No headless browser dependency or stealth bypass is enabled in `scraper/Cargo.toml`.

## Output & Review Checklist

When reviewing staged candidates (`<stage-dir>/run-<run_id>/`) or `review-summary.md` before manual catalog updates:

1. Check `candidate-manifest.json` (`manifest_complete: true`, `publication_eligibility`, pinned `BaseIdentity` commit SHA and `CatalogSnapshotDigest`).
2. Resolve every `conflict`, `pricing_drift`, `lifecycle_changed`, `new_alias`, and `new_provider` item in `review-queue.json` manually against primary provider documentation; these categories never permit auto-acceptance.
3. Verify `id`, `provider`, `status`, `release_date`, `context_window`, `max_output_tokens`, `modalities`, `capabilities`, `parameters`, `endpoint_family`, `pricing` / `pricing_offers` / `unpriced_reason`, and official `sources` URLs, updating `confidence` and `last_verified` only after independent primary-source verification.
4. Copy verified changes into the catalog worktree and run `cargo run -p almanac-validator` before committing.

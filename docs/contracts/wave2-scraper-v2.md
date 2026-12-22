# Wave 2 Scraper v2 Architecture, Traceability, and Contract Reconciliation

> Baseline commit: `6870b0aa3d35a0814c61a7e29a7076926bf04538` (plus F01 CLI/workflow integration).
> Status: Wave 2 implementation complete at source level; all provider live extractions remain `LIVE_SOURCE_UNVERIFIED` until authorized live verification runs are executed.

This document records the Wave 2 deliverable mapping across roadmap issues `BE-18 #73`, `BE-19 #74`, `BE-10 #64`, and `BE-22 #86`, summarizes the Scraper v2 architecture, lists remaining gaps and deferred capabilities, and documents the explicit reconciliation with closed backend PR [#49](https://github.com/wihlarkop/almanac/pull/49) and open frontend PR [`almanac-web#34`](https://github.com/wihlarkop/almanac-web/pull/34).

---

## 1. Issue-to-Module Traceability

| Issue | Scope | Implemented Modules & Files | Remaining Gaps / Deferred Capabilities |
|---|---|---|---|
| **BE-18** ([#73](https://github.com/wihlarkop/almanac/issues/73)) | Multi-source provider adapters, bounded transport, conditional HTTP cache, registry v2 | `scraper/src/sources.rs`, `scraper/src/engine.rs`, `scraper/src/http_cache.rs`, `scraper/src/adapters/mod.rs`, `scraper/src/adapters/structured_docs.rs`, `scraper/src/adapters/structured_json.rs`, `scraper/src/adapters/feeds.rs`, `scraper/src/adapters/legacy.rs`, `scraper/src/registry.rs`, `scraper/providers.json` | 4 wired proof adapters (`anthropic`, `google`, `mistral`, `cartesia`) + `TypeSafePublicApiAdapter` (`typesafe`) are `LIVE_SOURCE_UNVERIFIED` (no live provider requests executed in Wave 2). 54 legacy registrations (`24` custom + `30` generic) remain wrapped via `LegacySpiderAdapter`; `8` catalog providers remain unregistered (`haiper`, `hidream`, `kling`, `pika`, `reve`, `suno`, `synthesia`, `udio`). Browser/Kumo transport deferred. |
| **BE-19** ([#74](https://github.com/wihlarkop/almanac/issues/74)) | Typed observations, per-field evidence, deterministic conflict resolution, review queue | `scraper/src/observation.rs`, `scraper/src/evidence.rs`, `scraper/src/reconcile.rs`, `scraper/src/review_queue.rs` | Live benchmark ground truth for `QualityMetricsAvailability` (`precision`, `recall`, `freshness`) is unavailable and explicitly reported `Unavailable`. Full 817-model catalog audit (`BE-11 #65`) and creator-eligibility migration (`BE-16 #71`) remain separate follow-on work. |
| **BE-10** ([#64](https://github.com/wihlarkop/almanac/issues/64)) | Canonical modality-aware pricing contract, `pricing_offers`, schema/validator/API integration | `scraper/src/pricing_contract.rs`, `schema/model.schema.json`, `scraper/src/catalog.rs`, `scraper/src/catalog_validate.rs`, `validator/src/main.rs`, `server/src/catalog.rs`, `server/src/state.rs`, `server/src/routes/stats.rs`, `server/src/routes/compare.rs`, `server/src/routes/models.rs`, `server/src/routes/catalog.rs` | Per-model YAML population of `pricing_offers` and `unpriced_reason` across the 817-model catalog awaits primary-source review (`BE-11` / cohorts `BE-05..09`). `comparable_cost` remains `None` for non-comparable / multi-unit offers; cross-currency or cross-unit conversions are intentionally omitted. |
| **BE-22** ([#86](https://github.com/wihlarkop/almanac/issues/86)) | Isolated staging, base pinning, versioned manifest, full assembled tree validation, fail-closed writer & CLI | `scraper/src/staging_fs.rs`, `scraper/src/manifest.rs`, `scraper/src/staging_orchestrator.rs`, `scraper/src/writer.rs`, `scraper/src/catalog_validate.rs`, `scraper/src/main.rs`, `.github/workflows/scraper.yml`, `scraper/README.md` | Automatic Git commit / push / Draft PR publication is intentionally disabled (orchestration stops at `PublicationReadinessDecision::ReadyForHumanReview`). Scraping is manual only (`workflow_dispatch` or local CLI); scheduled scraping is out of scope by owner decision (`BE-12 #66`). |

---

## 2. Technical Architecture Summary

### 2.1 Multi-Source Adapters & Registry v2 (`BE-18`)

- **Source Contract (`scraper/src/sources.rs`):** `ProviderSourceAdapter` declares typed `SourceDescriptor` entries carrying `SourceKind` (`public_model_list_api`, `official_open_api_json`, `official_changelog`, `official_release_feed_rss`, `sitemap`, `structured_docs`, `static_html`, `json_ld_embedded`, `legacy_spider`), `SourceAuthority` (`first_party_creator`, `mixed_creator_host_platform`, `third_party_host_excluded`, `unverified`), `FieldCapability`, `SourceCoverageExpectation`, `FollowLinkPolicy`, and `SourceDisposition`. Extractions return `SourceExtractionOutput` with an explicit `SourceCoverageClaim` (`unverified`, `candidate_discovery_only`, `enumerated_listed_models_only`, `partial_or_subset`) — HTTP 200 or non-empty output never auto-promotes to full-catalog completeness.
- **Reusable Extractors & Proof Adapters (`scraper/src/adapters/`):**
  - `structured_docs.rs`: HTML feature-matrix tables (`extract_html_feature_matrix`), definition-list metadata (`extract_definition_list_metadata`), JSON-LD (`extract_json_ld_models`), `__NEXT_DATA__` (`extract_next_data_models`), bounded follow-links (`extract_bounded_follow_links`), and proof adapters `AnthropicDocsAdapter`, `GoogleGeminiDocsAdapter`, and `MistralDocsAdapter`.
  - `structured_json.rs`: JSON model-list (`extract_model_list_json`, `StructuredJsonListConfig`), OpenAPI 3.0/3.1 (`extract_openapi_models`, `OpenApiExtractConfig`), `PublicModelJsonAdapter`, and `TypeSafePublicApiAdapter` (BE-17 #72 proof adapter for TypeSafe AI's System One `Jev` family; emits `LIVE_SOURCE_UNVERIFIED` on non-API/HTML responses).
  - `feeds.rs`: XML-bounded sitemap (`extract_sitemap_urls`), RSS/Atom (`extract_rss_atom_feed`), HTML/Markdown changelog (`extract_changelog_entries`), and `ChangelogFeedAdapter` (including `ChangelogFeedAdapter::cartesia()`).
  - `legacy.rs`: `LegacySpiderAdapter` adapts existing `Spider` implementations into `ProviderSourceAdapter` while preserving candidate-only, unverified provenance and fail-closed pricing.
- **Registry (`scraper/src/registry.rs`):** Distinguishes `AdapterAvailability` (`LegacyOnly`, `MultiSourceProofAndLegacy`, `Unregistered`) across the 62-provider baseline (`24` custom + `30` generic + `8` unregistered, with `4` proof adapters wired into `run_registered_provider_v2`).

### 2.2 Bounded Transport & Conditional HTTP Cache (`BE-18`, `BE-03`)

- **Transport (`scraper/src/engine.rs`):** `run_provider_adapter` and `run_spider_receipt` enforce `CrawlLimits` (request, page, depth, byte, and timeout caps), private-IP / SSRF blocking, host and redirect allowlists, retry/backoff with `Retry-After` origin cooldowns, cancellation via `CancellationToken`, and structured `FetchReceipt` / `SourceRunReceipt` / `ProviderMultiSourceReceipt` outcomes (`Complete`, `Partial`, `Failed`, `Blocked`, `NoDiscovery`, `Unsupported`, `NotRun`, `Unverified`).
- **Conditional Cache (`scraper/src/http_cache.rs`):** `BoundedDiskConditionalCache` implements `ConditionalCache` keyed by `ConditionalCacheKey` (`provider_id`, `source_id`, `url`, `source_config_digest`). It persists only `etag`, `last_modified`, `content_type`, `body`, SHA-256 checksums, and timestamps — request headers and credentials are never persisted.

### 2.3 Typed Observations, Evidence, and Deterministic Review Queue (`BE-19`)

- **Observations (`scraper/src/observation.rs`):** `ModelObservationBundle` represents candidate facts with `FieldState<T>` (`Known`, `Unknown`, `NotApplicable`), `ObservedField<T>`, `Confidence` (`Official`, `Inferred`, `Community`, `Unknown`), `CreatorAttribution`, and `PricingDimensionObservation`, with `raw_excerpt` sanitized and bounded to `MAX_RAW_EXCERPT_BYTES` (`256` bytes).
- **Evidence (`scraper/src/evidence.rs`):** `extract_evidence_from_bundle` emits per-field `FieldEvidence` records. Newly scraped evidence always starts with `VerificationStatus::UnverifiedCandidate` and `verified_at: None`, even when `confidence == Confidence::Official`.
- **Conflict Resolution & Review Queue (`scraper/src/reconcile.rs`, `scraper/src/review_queue.rs`):**
  - `reconcile_observations` cross-checks observations and `SourceRunReceipt`s against `CatalogSnapshot`, protecting verified catalog fields from unverified overwrites and refusing to infer retirement from failed, blocked, or empty sources.
  - `ReviewQueueReport` (`REVIEW_QUEUE_SCHEMA_VERSION = 1`) classifies entries across 10 `ReviewCategory` values (`new_provider`, `new_model`, `new_alias`, `model_changed`, `pricing_drift`, `lifecycle_changed`, `source_stale`, `unverified`, `unsupported`, `conflict`) with deterministic `entry_id` hashes and `enforce_review_requirement` fail-closed gates (`ReviewRequirement::allows_auto_accept()` is always `false`).
  - `QualityMetricsAvailability` remains `Unavailable` without a verified ground-truth benchmark.

### 2.4 Canonical Modality-Aware Pricing Contract (`BE-10`)

- **Domain Model (`scraper/src/pricing_contract.rs`):**
  - `ExactDecimal` (`u128` mantissa + `u8` scale) avoids floating-point drift in rates and rescaling.
  - `ChargeComponent` binds `BillingMeter` (tokens, multimodal tokens, requests, search operations, images, audio seconds/minutes, characters, video seconds, pages, documents, 3D assets/generations, typed decisions, credits, custom), `BillingDirection`, `PricingModality`, `ComponentState` (`Published`, `Free`, `Unknown`, `NotPublished`, `NotApplicable`), `Denomination` (`IsoCurrency` vs. issuer-scoped `ProviderCredits`), `BillingScale`, and `BillingQualifiers`.
  - `PricingOffer` scopes components to `seller_id`, `SellerRole` (`Creator`, `FirstPartyHost`, `ThirdPartyHost`), optional `route`, `operation`, `region`, `tier_name`, `BillingMode`, and `effective_from`/`effective_until`.
  - `compare_components` and `compare_offer_lists` perform exact rational comparisons within compatible dimensions (e.g., `AudioSeconds` vs. `AudioMinutes`, `1K` vs. `1M` tokens) and return `IncompatibleDimensions`, `AmbiguousTier`, `ConflictingSource`, `MissingObservation`, or `UnknownState` rather than silently coercing currencies, credits, or modalities.
- **Catalog, Schema & API (`schema/model.schema.json`, `server/src/catalog.rs`, `server/src/routes/`):**
  - `schema/model.schema.json` and `Model` support optional `pricing_offers` (`Vec<PricingOfferDto>`) and optional `unpriced_reason`, while preserving existing `pricing` and `pricing_state` rules (`additionalProperties: false` remains enforced).

### 2.5 Isolated Staging, Base Pinning & Assembled Validation (`BE-22`)

- **Staging Filesystem (`scraper/src/staging_fs.rs`):** `StagingRoot::create_isolated` ensures staging directories live strictly outside `catalog_root`, rejects symlinks and Windows NTFS reparse points (`FILE_ATTRIBUTE_REPARSE_POINT`), validates identifiers and relative paths against traversal/reserved names/case collisions, and uses exclusive file creation (`write_exclusive_new`) and atomic replacement (`write_atomic_replace`).
- **Base Pinning & Manifest (`scraper/src/manifest.rs`):** `capture_base_identity` records verified `git` HEAD SHA + cleanliness alongside a deterministic `CatalogSnapshotDigest` across `providers/`, `models/`, and `aliases.yaml`. `CandidateManifest` (`CANDIDATE_MANIFEST_SCHEMA_VERSION = 1`) writes `manifest_complete: false` via `write_incomplete` before staging and transitions atomically to `manifest_complete: true` via `finalize_atomic` only after every disk artifact matches its SHA-256 and byte length. `reconcile_manifest_against_base` fails closed on stale bases, duplicate canonical IDs, collisions, or disk mismatches.
- **Full Assembled Validation (`scraper/src/staging_orchestrator.rs`, `scraper/src/catalog_validate.rs`):** `validate_staged_candidate_tree` and `validate_staged_manifest` assemble a temporary combined catalog tree (`providers/`, `models/`, `schema/`, `aliases.yaml` + verified staged candidates) outside `catalog_root`, run `catalog_validate::validate_catalog_tree_detailed` (shared with `almanac-validator`), check `SourceRunReceipt` cleanliness, and return `PublicationReadinessDecision` (`ReadyForHumanReview`, `NotEligible`, or `NoChanges`) without ever touching `catalog_root` or auto-publishing.

---

## 3. Reconciliation Note: Backend PR #49 & Almanac Web PR #34

### 3.1 Live PR Status

- `wihlarkop/almanac#49` (`feat/trust-surface-and-data-accuracy`) is **`CLOSED`** on GitHub and was not merged unchanged.
- `wihlarkop/almanac-web#34` (`feat/trust-surface-stats`) remains **`OPEN`** on GitHub and targets backend trust-surface and pricing-availability fields.

### 3.2 Compatible Elements Implemented in Wave 2

1. **Confidence Breakdown on `/api/v1/stats`:** `CatalogStats::models_by_confidence` (`server/src/catalog.rs`, computed in `server/src/state.rs`, documented on `GET /api/v1/stats` in `server/src/routes/stats.rs`).
2. **Optional `unpriced_reason` Field:** Added as an optional, nullable schema property (`schema/model.schema.json`), optional `Model::unpriced_reason` (`server/src/catalog.rs`), and optional field on `PricingBreakdownEntry` (`server/src/routes/compare.rs`). `unpriced_reason` is explanatory metadata only and never overrides `pricing_state`.
3. **Validator Warning for Missing Pricing Without Reason:** `validate_unpriced_reason_warning` (`scraper/src/catalog_validate.rs`, invoked during catalog validation) emits a warning when a non-retired model (such as `active` or `deprecated`) has missing pricing and lacks `unpriced_reason`.

### 3.3 Additive Wave 2 Extensions

1. **Typed Multi-Offer Pricing (`pricing_offers`):** Added `pricing_offers` to `schema/model.schema.json`, `Model::pricing_offers` (`PricingOfferDto` / `ChargeComponentDto` in `server/src/catalog.rs`), and `PricingBreakdownEntry::pricing_offers` (`server/src/routes/compare.rs`).
2. **Compare Comparability Guardrail (`comparability_note`):** Added `CompareSummary::comparability_note` on `/api/v1/compare` (`server/src/routes/compare.rs`) explaining when models cannot be ranked by text-token price (unknown/unpublished pricing, non-token modalities or charges, mixed currencies, or free/inapplicable pricing).
3. **Multi-Offer Pricing Availability Semantics:** `Model::pricing_is_available()` and `Model::pricing_is_missing()` (`server/src/catalog.rs`) account for both legacy `pricing` + `pricing_state` and typed `pricing_offers` components (`Published` / `Free` vs. `NotApplicable` / `Unknown` / `NotPublished`), driving `/api/v1/models` filters, `/api/v1/stats` (`models_without_pricing`), `/api/v1/compare`, and catalog coverage endpoints.

### 3.4 Explicitly Excluded from Wave 2

- **PR #49's stale `Cargo.lock`:** Not adopted; Wave 2 preserves the current audited workspace dependency lockfile.
- **PR #49's 25 unverified per-model YAML `unpriced_reason` annotations:** Excluded from Wave 2 because catalog-wide pricing/reason claims require primary-source verification rather than unverified bulk edits.

### 3.5 Remaining Work, Frontend Adaptations, and Compatibility Risks

- **Remaining Backend Work:** Cohort-by-cohort and `BE-11 #65` catalog verification to populate primary-source-backed `unpriced_reason` and `pricing_offers` entries across the 817-model catalog (never inferring `free` from legacy `0.0` prices).
- **Required `almanac-web` PR #34 Adaptations:**
  - Extend TypeScript `ModelStatus` union to include `unknown` (from BE-02).
  - Add optional metadata-state fields (`context_window_state`, `max_output_tokens_state`, `modalities_state`, `capabilities_state`, `parameters_state`, `pricing_state`), optional `unpriced_reason`, optional `pricing_offers`, and optional `CompareSummary.comparability_note`.
  - Preserve omitted/nullable API JSON handling for unknown fields and treat `pricing_state: unknown` / `not_published` / `not_applicable` as distinct from `free`.
  - Consume `models_by_confidence` and `models_without_pricing` using Wave 2's multi-offer `pricing_is_missing` semantics.
- **Compatibility & Deployment Risk:** **The updated backend must deploy before `almanac-web` PR #34** so `/api/v1/stats` (`models_by_confidence`), `/api/v1/models` (`pricing_state`, `unpriced_reason`, `pricing_offers`), and `/api/v1/compare` (`comparability_note`, `unpriced_reason`, `pricing_offers`) are live when the frontend reads them. Frontend views must not rank models by raw `input`/`output` when `comparability_note` is present or `pricing_is_available()` is false.

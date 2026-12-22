# Wave 7 roadmap reconciliation

Audit date: 2026-12-22. Base: `main` at `7ff95198cdab226eeee13af6115faa61a95277d9`. Inputs: open and closed issues (with comments), merged PRs, and source inspection. Nothing was built, run or deployed for this audit. Test and check results quoted below come from earlier PR receipts. The tables below do not assess Wave 7 lane outcomes; those are in [Wave 7 outcome](#wave-7-outcome).

Classes: **IMPL** (IMPLEMENTED), **PARTIAL** (PARTIALLY_IMPLEMENTED), **NOT** (NOT_IMPLEMENTED), **SUPER** (SUPERSEDED), **OOS** (OUT_OF_SCOPE), **DEFER** (DEFERRED_OPERATIONAL_ACCEPTANCE), **W7-0x** (IN WAVE 7).

Owner decisions applied: manual-first maintenance, so scheduled scraping, continuous discovery, automated PR creation, auto publication, auto-merge and official SDKs are OOS or SUPER. New automated tests are not authorized (`AGENTS.md` 0A), so test-authoring acceptance text in older issues is SUPER.

## Merge references

| PR | Merge SHA | Content |
| --- | --- | --- |
| #76, #77, #78 | `90e88ff`, `e61932c`, `2d42787` | Creator audit, CI and security, coverage audit |
| #79, #80, #84 | `1f76228`, `249d773`, `ddf1bc7` | Pricing design, API baseline, fail-closed metadata |
| #97 | `3956a64` | Scraper transport, catalog recovery, dependency repair |
| #100 | `72b555c` | Scraper v2 adapters, evidence, pricing offers, staging |
| #102 | `8d708c4` | Creator coverage, Decision APIs |
| #104, #105, #106 | `9c854b4`, `4be3288`, `d784f1c` | Scraper reliability and provider evaluation |
| #107 | `3df04eb` | Catalog refresh |
| #108 | `54a8950` | REST API contract (Wave 5) |
| #109 | `7ff9519` | Runtime operations (Wave 6) |

## Focus issues

| Issue | Requirement | Class | Evidence |
| --- | --- | --- | --- |
| BE-11 #65 | Re-verification policy | PARTIAL | 90 day threshold `server/src/routes/catalog.rs:12`, validator freshness report. No written per-provider cadence |
| | Audit all entries, classify stale, missing, ambiguous | PARTIAL | #107 lane receipts `docs/audits/w43-*`; 390 models still older than 90 days (#52 comment 2026-12-18) |
| | Provenance for changed facts, explicit unverified outcomes | IMPL | #107, `docs/audits/w43-integrated-review-manifest.md` |
| BE-12 #66 | Manual `workflow_dispatch`, read-only, run receipts | IMPL | #100; `.github/workflows/scraper.yml:7` |
| | Clear statuses, provider rate limits, no anti-bot bypass | IMPL | #97, #100; `scraper/src/engine.rs:290,338,658` |
| | Scheduled cadence | OOS | Owner decision. A commented cron template remains at `.github/workflows/scraper.yml:4-6` (W7-02 path) |
| | Draft PRs for validator-clean diffs | OOS | Owner decision |
| | Documented rollback and manual operation | W7-02, W7-06 | |
| BE-14 #68 | Measured baseline and comparison | IMPL | #80 `docs/benchmarks/be14-api-baseline.md`; comparison is only in the PR #109 receipt |
| | Cache scoping, invalidation, ETag, proxy trust, Redis failure, shutdown, metrics, health | IMPL | #109; `server/src/request.rs:457,680`, `server/src/main.rs:150` |
| | Production docs without unverified claims | IMPL | #109 `docs/deployment.md` |
| | Live production performance | DEFER | Not measured |
| BE-15 #69 | Catalog snapshot identifier and version metadata | W7-04 | ETag exists, `server/src/state.rs:161` |
| | Change categories, release notes, self-host adoption | W7-05, W7-07 | `CHANGELOG.md` stops at 0.1.0 while the workspace is 0.27.0 |
| | Rollback to known-good snapshot | W7-06 | |
| | SDK release workflow | OOS | Owner decision |
| | Web cross-repo acceptance | DEFER | almanac-web PR #34 open; contract notes in `docs/contracts/w3-decision-api-and-web-compat.md` |
| BE-20 #75 | Eligibility screening and classification | IMPL | #76; `AGENTS.md` 1A |
| | Evidence-backed creator onboarding, TypeSafe candidate | IMPL | #102 (28 creators), `providers/typesafe.yaml` |
| | Candidate queue with evidence and retrieval date | PARTIAL | `NewProvider` category `scraper/src/review_queue.rs:34`; creator research is manual, `docs/audits/w3-creator-discovery.md` |
| | Manual contribution path for new creators | W7-03 | |
| | Continuous or scheduled discovery | SUPER | Owner decision |
| BE-21 #85 | Writer to loader round trip, pricing state cases | IMPL | #97; `scraper/tests/catalog_roundtrip.rs:9,54` |
| | Typed currency and unit comparison, no enrichment of unknown | IMPL | `scraper/src/diff.rs:105` |
| | Fail on missing root, duplicates, mismatch, partial walk | IMPL | `scraper/src/catalog.rs:227-315` |
| | No retirement from partial runs, deterministic conflicts | IMPL | `scraper/src/diff.rs:154`, `scraper/src/reconcile.rs` |
| BE-22 #86 | Pinned base, manifest, isolated staging, dry-run default | IMPL | #100; `scraper/src/manifest.rs:40`, `scraper/src/staging_fs.rs:466` |
| | Distinct statuses, unknown provider nonzero, reports on failure | IMPL | Exit codes in `scraper/README.md`; `scraper/tests/workflow_contract.rs` |
| | No-clobber, path and symlink containment | IMPL | `scraper/src/staging_fs.rs:371` |
| | Validate combined tree, refuse stale or failed publication | IMPL | `scraper/src/staging_orchestrator.rs`; direct writes disabled `scraper/src/main.rs:176` |
| | Draft PR creation and post-rebase publication | OOS | Owner decision; maintainer opens PRs by hand |
| | README matches fail-closed behavior | PARTIAL | `scraper/README.md` still quotes 1,104 models (W7-02 path) |
| BE-23 #87 | Representation ETag, 304 headers, weak and list matching | IMPL | #108, #109; `server/src/request.rs:680` |
| | Alias-inclusive deterministic revision, reload consistency | IMPL | `server/src/state.rs:161`, generation in cache key (`server/src/cache.rs`) |
| | Health excluded, fresh request metadata on hits | IMPL | `server/src/request.rs`, `server/src/cache.rs` |
| | Bounded memory, expiry, Redis deadlines, no-op pass-through | IMPL | `server/src/cache.rs:20,26,450` |
| | Exact-SHA rebenchmark | IMPL | PR #109 receipt |
| BE-24 #88 | Trusted proxy allowlist, bounded limiter, Redis fallback | IMPL | #109; `server/src/request.rs:135,457` |
| | Limiter namespaced to the service | PARTIAL | Fixed prefix `almanac:rl:` at `server/src/request.rs:255`, not per deployment |
| | Explicit zero and invalid config policy | PARTIAL | `RATE_LIMIT_RPS=0` rejects all requests but is undocumented; unknown backend values silently default, `server/src/config.rs:11,29` |
| | Bounded startup Redis work | NOT | No deadline at `server/src/main.rs:264`; about 35 s startup observed in PR #109 |
| | Bounded in-flight requests | NOT | No concurrency limit layer in `server/src` |
| | Central query validation and limits | IMPL | #108; `server/src/routes/models.rs:15,364` |
| | Error envelopes, CORS allow and expose headers | IMPL | `server/src/routes/mod.rs:98-110`, `server/src/request.rs:321` |
| BE-25 #89 | Strict loading, propagate walk and alias errors, reject duplicates | W7-06 | Base gaps at `server/src/state.rs:421,445,460` |
| | Atomic publication, keep last known good | PARTIAL, W7-06 | #109 `server/src/state.rs:66`; semantic validation is Wave 7 |
| | Consistent API and validator pricing counters | NOT | `validator/src/main.rs:170` counts object presence (see gaps) |
| | Stable revision separate from server version | W7-04 | |
| BE-26 #90 | Error contract: 422, 405, `/stats` | IMPL | #108; `docs/api-contracts.md:81,88,158` |
| | Copy and paste quickstart and typed examples | W7-07 | |
| | Expanded smoke suite with negative and pagination cases | NOT | `scripts/smoke-production.ps1` unchanged (see gaps) |
| | OpenAPI contract fixtures, generated client smoke | SUPER | No new tests, no SDKs |
| | Live production smoke | DEFER | |

## Other issues

| Issue | State | Class | Evidence and residual |
| --- | --- | --- | --- |
| BE-01 #55 | closed | IMPL | #77 |
| BE-02 #56 | open | IMPL | #84, #100. Unknown states explicit. Web handoff is DEFER |
| BE-03 #57 | open | IMPL | #97, #100; `scraper/src/engine.rs:41,290,338`. Robots and terms compliance is maintainer procedure, not code |
| BE-04 #58 | open | IMPL | #78, #106; `scraper/providers.json`, 82 custom and 8 honestly unregistered of 90. Live success is DEFER |
| BE-05..09 #59-#63 | open | PARTIAL | #104 to #107 reviewed providers and improved spiders. Static pricing gaps, stale records and unregistered providers remain. Ongoing manual maintenance |
| BE-10 #64 | open | IMPL (backend) | #79, #100, #107; `scraper/src/pricing_contract.rs`. Web rendering is DEFER |
| BE-13 #67 | closed | IMPL, SDK part OOS | #108 |
| BE-16 #71 | closed | IMPL | #76 |
| BE-17 #72 | open | IMPL | #100, #102, #107; `providers/typesafe.yaml`, `models/typesafe/`. Authenticated API check is DEFER |
| BE-18 #73 | open | IMPL | #100, #106; `scraper/src/adapters/`. Browser transport not required. Live coverage is DEFER |
| BE-19 #74 | open | PARTIAL | #100; `scraper/src/evidence.rs`, `review_queue.rs`. Quality benchmarking reports `Unavailable`; draft PR proposals OOS; rollback is W7-06 |
| #94 | open | IMPL | #97: `serde_json` 1.0.157, `url` 2.5.9 in `Cargo.lock`; audit PASS in PR #109 receipt. #95 closed unmerged |
| #101 | open | IMPL | #102, #107: 32 native decision models across 15 providers, `decision=true` filter. Web and live checks DEFER |
| ROADMAP #52 | open | PARTIAL | Ledger lacks the Wave 6 receipt; checklist boxes are stale |
| OPS #53 | open | PARTIAL | Ledger lacks the Wave 6 receipt |
| QA #54 | open | DEFER | Owner manual acceptance NOT RUN |

## Wave 7 outcome

The tables above classify the base commit. This section records what the integrated branch adds. It is source only: build, tests, validator and live checks are `NOT RUN`, SOURCE REVIEW PENDING.

| Lane | Delivered |
| --- | --- |
| W7-02 | Run receipts keep `no_change`, `partial`, `failed`, `candidates` and `not_run` distinct and list staged candidates. A cancelled staging run is never eligible, and its manifest stays incomplete with the cancellation recorded. Disabled cron template removed. [Manual scraper guide](../operations/manual-scraper.md) |
| W7-03 | [CONTRIBUTING.md](../../CONTRIBUTING.md), `docs/contributing/`, pull request template |
| W7-04 | `GET /api/v1/catalog/version`, `X-Catalog-Revision` header, `catalog_revision` and `api_version` fields. [Contract](../contracts/w7-catalog-identity.md) |
| W7-05 | `catalog-diff` validator subcommand, [manual release guide](../operations/catalog-releases.md), validator missing-pricing count aligned with the API |
| W7-06 | The server rejects empty, unreadable, duplicated or dangling catalogs, links and misplaced files, ambiguous unqualified references, contradictory lifecycle and pricing states, and detected concurrent updates, at startup and reload. The validator applies the same path rules. [Rollback guide](../operations/catalog-rollback.md). BE-24: 5 s Redis startup deadline, warning for unknown backend values |
| W7-07 | [Consumer guide](../api-consumers.md), corrected API contract and OpenAPI text |

Remaining gaps, not covered by Wave 7:

1. BE-24 #88: no limit on in-flight requests. The Redis limiter key prefix is fixed, not per deployment. `RATE_LIMIT_RPS=0` rejects every counted request, which the API contract documents but the deployment guide does not. Unknown backend values warn and keep the default instead of failing startup.
2. BE-25 #89: the server does not enforce every validator rule. JSON Schema, official source requirements for `confidence: official`, and detailed offer rules stay in the validator and CI. The shared rules exist twice, in `server/src/state.rs` and `scraper/src/catalog_validate.rs`.
3. BE-25 #89: complete snapshot integrity is not claimed. Double reads and the Git lock check detect most concurrent updates, but an in-place update that pauses without a Git lock can still pass as a consistent mixture. Only switching `DATA_DIR` between complete release directories excludes that. See the [rollback guide](../operations/catalog-rollback.md).
4. BE-25 #89: the server accepts the same model id under different providers, while the validator enforces globally unique ids. An unqualified alias target or replacement to such an id is rejected.
5. BE-26 #90: `scripts/smoke-production.ps1` has no negative or pagination cases. The documented examples have not been executed.
6. The scraper's own comparison loader (`scraper/src/catalog.rs`) still skips `.yml` and upper-case YAML files and nested provider files, so a dry run could report an existing model as new. Staged candidates are not affected, because the validator checks the combined tree.
7. `AGENTS.md` section 1 still quotes 62 providers and 817 models. Owner decision.

## Stale roadmap references corrected

In `docs/ROADMAP.md`: Wave 6 "in progress" and Wave 5 "IN_PROGRESS" status; 2026-11-17 baseline relabelled historical; optional schedule in BE-12; "continuously discovering" heading and BE-20 row; scraper flow ending in an automated "Draft catalog PR"; scheduled source checks; backend PR #49 described as open work; tests "during implementation" (now after SOURCE GO). In `TODO.md`: SDK items removed; benchmark item ticked; deployment blueprint left open. `scraper/README.md`, `README.md` and `CHANGELOG.md` belong to other lanes.

## Issue closeout recommendations for ChatGPT

No issue was closed or edited. An issue is listed for closure only when its remaining acceptance text is met, is a deferred live check, or is superseded by the manual-first policy.

**Close now**

| Issues | Note for the closing comment |
| --- | --- |
| #56, #57, #58, #73, #85, #87, #94, #101 | Merged. Live and web checks stay DEFER |
| #68 | Uncached search is slower than the baseline: p95 50.6 to 65.6 ms, 23.4 to 21.0 requests per second. Live performance is DEFER |
| #72 | The authenticated API check is DEFER |

**Close after the Wave 7 merge, if the review accepts the cancellation repair**

| Issue | Superseded by manual-first maintenance |
| --- | --- |
| #66 | Scheduled cadence, automated draft PRs |
| #86 | Automated draft PR creation and publication after rebase |

**Keep open**

| Issue | Unmet acceptance |
| --- | --- |
| #64 | Web rendering is not aligned. Tracked in almanac-web #40 and #42; can close if the owner moves that scope there |
| #69 | Cross-repo web verification and compatibility matrix. The SDK part is superseded |
| #74 | Per-provider quality score reports `Unavailable`; web presentation. Draft PR proposals are superseded |
| #75 | Candidate queue has no retrieval date or creator proof. Continuous discovery is superseded |
| #88 | Gap 1. The offline tests it lists were not added |
| #89 | Gaps 2 to 4. The tests and the local and Docker reproduction it lists were not done |
| #90 | Gap 5. Expanded smoke suite, response contract validation, typed client smoke and live smoke |
| #65, #59, #60, #61, #62, #63 | Stale and unverified records remain |
| #52, #53, #54 | Ledgers. #52 and #53 lack a Wave 6 receipt; #54 stays NOT RUN |

Test authoring listed in #88, #89 and #90 is not authorized under `AGENTS.md` 0A. The owner can drop it from the acceptance text, which narrows these issues but does not complete them.

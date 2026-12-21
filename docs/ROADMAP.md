# Almanac development roadmap

> Snapshot updated: **2026-12-21**. Wave 5 PR #108 (`BE-13 #67`) is merged on `main` at `54a89506f8eb350e9ef9deed81f1c2c26c4c3dfa`. Wave 6 (`BE-14 #68` — performance, security & runtime operations) is in progress on `codex/wave6-integrated`; exact-source review passed and consolidated Windows checks passed. Reproducible performance comparison and Redis/Docker/Unix acceptance remain pending. [Canonical GitHub ROADMAP-001 #52](https://github.com/wihlarkop/almanac/issues/52) is the execution/DAG ledger; individual linked issues are the requirement and acceptance contracts. This document is a human-readable repo-local mirror. **Unauthorized future items remain PROPOSED** until the owner authorizes a bounded issue/phase/batch. Check live GitHub state before dispatch.

## Delivery status snapshot (2026-12-18)

- **Wave 1 & Wave 2 (MERGED on `main`):** PR #100 (`72b555c999d1d6e097698f1d64391a5d0e2ca3fe`) landed BE-01/BE-02/BE-03/BE-10/BE-18/BE-19 foundations (`Observation`, `PricingContract`, conditional HTTP cache/SSRF guards, `TypeSafePublicApiAdapter` scaffold, proof adapters, and transactional staging). Prior backend PR #49 is closed (`mergedAt: null`); BE-16 creator-eligibility policy (#71) is closed/complete.
- **Wave 3 (MERGED on `main` at `8d708c42d1ab3be1626f1b60e1f14a3684531af0`):** Landed native Decision API contracts (#101, BE-17 #72), cohort updates (BE-05..09 #59–#63), and 28 new first-party creators (90 providers, 1,107 model YAMLs, 353 aliases).
- **Wave 4 & Wave 4.1 (MERGED on `main` at `4be32883c776bc601e30c44fb06461c3c98141f3`, PR #104 & #105):** Landed creator-only ownership cleanup (`90` providers, `1,104` models, `350` aliases, `23` Decision API models across `10` providers), gzip/CrawlLimits/Hume/Anthropic lifecycle & replacement isolation fixes, and Wave 4.1 live acceptance (`60` complete, `20` partial, `1` no_discovery, `0` failed, `0` blocked, `9` unregistered).
- **Wave 4.2 (MERGED, PR #106, `main` at `d784f1c7bb5829929492981b8a451c87a8a355d6`):**
  - **90-provider multi-lane evaluation & spider repairs (Lanes A–F + G):** Audited all `90` providers across 6 disjoint provider lanes (`16 + 18 + 8 + 15 + 13 + 20 = 90`); promoted `kling` (`https://kling.ai/llms.txt`) to custom spider registration (`82` custom, `0` generic, `8` unregistered); switched `adobe` to official Firefly OpenAPI JSON (`AdobeDocs/ffs-firefly-api`); upgraded `partial` spiders (`ai21` pricing cards, `alibaba`, `amazon`, `baidu`, `bytedance`, `deepgram` JSON-LD pricing, `ibm`, `ideogram`, `meta`, `microsoft`, `minimax`, `nomic`, `nvidia`, `pika`, `tencent`, `upstage`, `xiaomi`) while preserving `cohere.com/pricing` & `docs.reka.ai/pricing.md` for honest static-pricing disposition; fixed `cloudflare/clef*` & `feeds.rs` `-latest` (`cartesia/sonic-latest`) alias conflicts; unblocked `GoogleGeminiDocsAdapter` follow links (`gemini-decision-2.md`), `AnthropicDocsAdapter` `/models/*/overview` links, `LiquidSpider` Decision/library `.md` docs, and `hf.rs` runtime/quant suffix filters (`-vllm`, `-dflash2`, `-sat`, `-mtps`, `-16bit`, `-8bit`).
  - **Candidate & ownership audit (Lane H + R01–R03):** Re-verified all `1,235` Wave 4.1 `new_model` candidates with live HF and official-doc checks (`685` `verified_original_first_party_model` with zero `legacy_spider_unverified`, `229` `packaging_or_runtime_variant`, `168` `derivative_or_third_party_model`, `62` `existing_model_or_alias`, `41` `insufficient_evidence`, `40` `extraction_artifact`, `10` `duplicate`; preserved in [w42-candidate-classification.tsv](audits/w42-candidate-classification.tsv)), repaired pricing extraction integrity (`voyageai.rs`, `inception.rs`, `sarvam.rs`, `deepgram.rs`, `ai21.rs`, `jina.rs`, `recraft.rs`, typed `ProviderSourceAdapter`s in `registry.rs`), and tightened `cloudflare.rs` creator-only model declarations in [w42-provider-evaluation-and-ownership.md](audits/w42-provider-evaluation-and-ownership.md) with zero uncontrolled catalog publication.
  - **Source and scrape boundary:** the merge records Wave 4.2 source review and acceptance as complete, but its latest all-provider staging run was publication-ineligible because of two transient Baidu and StepFun fetch failures. No catalog publication was authorized.
- **Wave 4.3 — FULL CREATOR-ONLY CATALOG REFRESH (branch `codex/wave4-3-integrated`, MERGED at `3df04eb4054183efa908b0119280b65d12cef4f2`):** Continues from Wave 4.2 merge d784f1c7bb5829929492981b8a451c87a8a355d6. Candidate inventory is 90 providers, 1,232 model YAMLs, 331 aliases, and 32 native Decision API models across 15 providers (base: 90 / 1,104 / 350 / 23 across 10; delta: +128 models, -19 aliases, +9 native Decision API models across five providers). Six nonoverlapping lane receipts account for 3,104 unique provider/model identities and every baseline model path. W41's 1,235 identities include the 685 ownership-verified subset; W42 has 1,696 primary candidates and 1,705 `new_model` queue rows, with all nine queue-only items classified. Neither publication-ineligible W42 staged tree was promoted. All 67 pricing drifts and 30 conflicts have item-level receipts; all 331 aliases resolve, with 19 removals and three evidence-backed retargets. The R07–R09 repair receipt records all 98 exact hosted errors individually (42 billing, 31 official provenance, 25 lifecycle/replacement); corrections preserve conditional rates, current first-party roots, source-backed `no_documented_successor` evidence, and unknown dates. A temporary whole-catalog static mirror of Rust/schema/catalog rules reports 0 unexplained errors over all providers, models, aliases, and Decision API records. The 25 lifecycle findings are represented by source-scoped absence evidence, not fabricated successors; Respan Span-01 Lite's unpublished route remains unasserted. On prior reviewed HEAD `468fd735c18514fc59f0d0a3e205d5c1e417d670`, Validate #50240525315 failed with 98 errors and Docker #50240525143 passed including smoke. On the subsequent reviewed input HEAD `985431f4608474ae899337514f8722eec4569431`, owner-reported Validate #50254985635 passed formatting, strict Clippy, catalog validation (1,323 files), scraper registry, 52 scraper tests, and 30 server unit tests but failed 80 API tests during catalog loading; Docker #50254985687 built the image and failed smoke. R10 adds the missing server lifecycle enum variant; R11 makes billing mode explicit in offer identity and rejects conflicts. Updated-head hosted status is not polled. Fresh exact-HEAD SOURCE REVIEW remains pending. Independent exact-HEAD SOURCE GO remains pending. Local validator execution, builds, tests, and Docker checks were not run before that gate; owner manual acceptance, publication, deployment, and main merge remain pending or unauthorized. See [integrated repair manifest](audits/w43-integrated-review-manifest.md).

## Product mission and boundaries

Almanac is the **developer-facing** source of truth and public Rust/Axum REST API for **model-creator (developer/owner)** metadata, API identifiers and aliases, lifecycle, modalities, capability/parameter compatibility, pricing, source provenance, freshness and discovery. **Provider means first-party model developer, never merely the host/router/reseller.** New verified model creators are added beyond the historical 62-provider baseline; companies with both first-party models and third-party hosting appear only for models they authored. The website [almanac-web](https://github.com/wihlarkop/almanac-web) presents this API to users; it does not own another catalog. Preserve existing schema/validator and an easily deployable self-hosted API; no inference gateway, paid provider proxy, or unapproved credentials feature.

## Verified baseline and current risks (main, 2026-11-17)

- Repository `main` commit at planning time: `acad1dad586aa4389a1c4463ac0fb6a96f49d066`. Catalog files: **817 `models/<provider>/*.yaml` + 62 `providers/*.yaml`**; README says 292 aliases (not re-counted here). Do not confuse count with freshness or correctness.
- Scraper dispatch: **24 custom + 30 generic = 54 registrations**. Eight provider catalog entries have **no scraper registration**: `haiper`, `hidream`, `kling`, `pika`, `reve`, `suno`, `synthesia`, `udio`. A registration is not evidence of successful extraction.
- `scraper/src/writer.rs` generates potentially misleading fallback 4096 input/output context, zero prices, guessed capabilities, assumed active model and a fresh date. [BE-02](https://github.com/wihlarkop/almanac/issues/56) must make unknown values explicit before auto-generated catalog changes can be trusted.
- `scraper/src/engine.rs` currently processes HTTP responses without checking non-2xx status before HTML extraction; error/zero-result distinctions, host boundaries and backoff need review. The manual scraper workflow has `workflow_dispatch` only; no scheduled automation is presently asserted.
- Existing backend [PR #49](https://github.com/wihlarkop/almanac/pull/49) is **closed unmerged**; it is not a merged dependency. Related Almanac Web [PR #34](https://github.com/wihlarkop/almanac-web/pull/34) remains open and depends on backend compatibility.
- Preserve existing CI/checks, but do not add automated tests without explicit owner request. For authorized changes, follow `AGENTS.md` Section 0C: exact-HEAD source review precedes builds and existing verification.

## Proposed implementation issues and dependencies

| Phase | Issue / deliverable | Strict implementation dependencies | Parallel eligibility |
| --- | --- | --- | --- |
| P0 stability | [BE-01 #55](https://github.com/wihlarkop/almanac/issues/55) — CI, audit, lockfile, baseline | none | independent of BE-04 source inventory |
| P0 safe data | [BE-02 #56](https://github.com/wihlarkop/almanac/issues/56) — fail-closed unknown metadata and writer/schema | BE-01 checks | schema/validator/writer single writer |
| P0 scraper core | [BE-03 #57](https://github.com/wihlarkop/almanac/issues/57) — transport, extraction, host bounds, error receipts | BE-01, BE-02 | scraper core single writer |
| P0 coverage | [BE-04 #58](https://github.com/wihlarkop/almanac/issues/58) — inventory 62, add eight registrations | research: none; integration: BE-03 for shared dispatch | inventory in parallel, one registry writer |
| P1 core model cohort | [BE-05 #59](https://github.com/wihlarkop/almanac/issues/59) — seven core providers | BE-02, BE-03, BE-04, **BE-16 creator eligibility** | provider-owned disjoint paths |
| P1 cloud/open-weight | [BE-06 #60](https://github.com/wihlarkop/almanac/issues/60) — eight platform providers | BE-02, BE-03, BE-04, **BE-16 creator eligibility** | alongside BE-05/07/08/09 |
| P1 long tail | [BE-07 #61](https://github.com/wihlarkop/almanac/issues/61) — 18 chat/search/embedding providers | BE-02, BE-03, BE-04, **BE-16 creator eligibility** | alongside other cohorts |
| P1 speech/music | [BE-08 #62](https://github.com/wihlarkop/almanac/issues/62) — nine speech/audio/music providers | BE-02, BE-03, BE-04, **BE-16 creator eligibility**, plus BE-10 if new pricing units are needed | disjoint provider paths |
| P1 visual/3D | [BE-09 #63](https://github.com/wihlarkop/almanac/issues/63) — 20 image/video/3D providers | BE-02, BE-03, BE-04, **BE-16 creator eligibility**, plus BE-10 if new pricing units are needed | disjoint provider paths |
| P1 pricing contract | [BE-10 #64](https://github.com/wihlarkop/almanac/issues/64) — modality pricing/provenance semantics | BE-02; review PR #49 overlap | schema/API owner; parallel read-only research |
| P1 catalog audit | [BE-11 #65](https://github.com/wihlarkop/almanac/issues/65) — lifecycle, source verification and alias freshness for 817 entries | BE-02, BE-04; review relevant cohort outputs and BE-10 | shard source research, serialize alias/schema integration |
| P1 safe automation | [BE-12 #66](https://github.com/wihlarkop/almanac/issues/66) — review-only discovery runs and optional schedule | BE-03, BE-04 and at least one verified provider flow | workflow owner; **schedule requires owner authorization** |
| P2 API developer experience | [BE-13 #67](https://github.com/wihlarkop/almanac/issues/67) — OpenAPI interoperability, filters/compare/validation (official SDKs removed from Wave 5 and all planned later waves; community SDKs welcome independently) | BE-01, BE-02, BE-10 for changed contracts | route owners if disjoint |
| P2 runtime operations | [BE-14 #68](https://github.com/wihlarkop/almanac/issues/68) — benchmarks/cache/metrics/rate limits/deploy docs | BE-01; BE-13 for public API behavior changes only | independently after baseline |
| P2 release integration | [BE-15 #69](https://github.com/wihlarkop/almanac/issues/69) — data versioning, consumer contracts, rollback/acceptance | BE-10, BE-11, BE-13 + matching web changes | integrated final owner |

**DAG is dependency-based, not a forced global wave barrier.** For example, BE-14 can proceed after BE-01 without waiting for a separate long-tail provider cohort. Read-only provider gap research can start while schema work is still blocked. Implement shared-contract-dependent provider writers only against an authorized verified integrated prerequisite, not a speculative stub. Work within one explicitly authorized multi-feature batch may use traceable staged integration/stacked PRs, but cannot bypass security/data truth or cross-repo compatibility gates.

## Complete 62-provider coverage ownership — five nonoverlapping cohorts

| Provider cohort | Count | Provider IDs |
| --- | ---: | --- |
| [BE-05](https://github.com/wihlarkop/almanac/issues/59) Core LLM | 7 | `openai`, `anthropic`, `google`, `xai`, `mistral`, `deepseek`, `cohere` |
| [BE-06](https://github.com/wihlarkop/almanac/issues/60) Platforms / open weights | 8 | `amazon`, `microsoft`, `meta`, `alibaba`, `bytedance`, `tencent`, `baidu`, `nvidia` |
| [BE-07](https://github.com/wihlarkop/almanac/issues/61) Chat/search/embeddings | 18 | `ai21`, `ibm`, `inception`, `inflection`, `jina`, `minimax`, `moonshot`, `naver`, `nomic`, `perplexity`, `reka`, `stepfun`, `upstage`, `voyageai`, `writer`, `xiaomi`, `yi`, `zai` |
| [BE-08](https://github.com/wihlarkop/almanac/issues/62) Audio/music | 9 | `assemblyai`, `cartesia`, `deepgram`, `elevenlabs`, `inworld`, `lmnt`, `playht`, `suno`, `udio` |
| [BE-09](https://github.com/wihlarkop/almanac/issues/63) Image/video/3D | 20 | `adobe`, `bfl`, `haiper`, `heygen`, `hidream`, `ideogram`, `kling`, `leonardo`, `lightricks`, `luma`, `meshy`, `pika`, `pixverse`, `recraft`, `reve`, `runway`, `stabilityai`, `synthesia`, `tripo`, `vidu` |
| **Total** | **62** | All catalog provider IDs present at planning time |

Provider **availability and scraper feasibility must be verified**. Some offerings may be consumer-only or restrict official API/document access; mark unsupported, blocked or unknown instead of fabricating model information. Work on each cohort may be split further into provider-specific worktrees with exclusive YAML/spider ownership.

## Definition of done per provider

1. Match provider catalog IDs, documented API model IDs/aliases and official current source(s); record every source URL, last verified timestamp, jurisdiction/region/version qualification and scraping method.
2. Verify status, release/deprecation/sunset/replacement, context/output limits, input/output modality, supported parameter/capability and provider price unit/tier. Distinguish **not found**, **not published**, **not applicable** and **known free**.
3. Confirm parser errors and 403/429/5xx do not silently replace catalog data; produce discovery/diff and source confidence with no false retirement inferred from missing docs.
4. Validate changed YAML/schema with current Rust validator and relevant checks; compare to baseline. Review scraped new entries manually before merging and record unresolved fields; no fabricated defaults.
5. Source review + GitHub CI do **not** prove current live API provider availability or production deployment. Record unperformed live checks as `NOT RUN`.

## API and web handoff

- Backend changes to `Model`, `Pricing`, catalog stats, statuses, aliases or validation must include compatibility notes and corresponding [frontend issues](https://github.com/wihlarkop/almanac-web/issues/35).
- Fix/review existing [backend PR #49](https://github.com/wihlarkop/almanac/pull/49) and [web PR #34](https://github.com/wihlarkop/almanac-web/pull/34) **in place** where overlapping. Do not assume either merged; verify exact SHA and deploy API first when the web requires new fields.
- Keep `/api/v1` backward compatibility unless explicitly approved; schema/OpenAPI type changes, caching and pricing unit changes must be audited as contracts.
- **P2 developer experience / SDK scope ([BE-13 #67](https://github.com/wihlarkop/almanac/issues/67), [ROADMAP-001 #52](https://github.com/wihlarkop/almanac/issues/52)):** Official SDK development is removed from Wave 5 and all planned later waves (no official client generation, SDK packaging, release, or maintenance). Preserve public REST API and OpenAPI interoperability; community-maintained SDKs remain welcome independently.


## New owner-approved catalog direction (2026-11-17): **model creators only**

This policy supersedes treating an inference seller/host as a `provider` solely because its API serves a model:

| Role | Almanac handling | Example |
| --- | --- | --- |
| Model **developer / owning lab** | **Include** original first-party model families, regardless of proprietary/API-only/open-weight distribution | TypeSafe AI develops Jev; Anthropic develops Claude |
| Mixed model developer + cloud/host | **Include only internally authored model families**, not third-party families visible in its platform | Amazon Nova/Titan and Microsoft Phi are eligible, but unrelated Bedrock/Foundry listings are not their models |
| Inference provider / model host / reseller / marketplace / aggregator | **Exclude as a creator** when it merely serves someone else's model. Could later be modeled as optional non-authoritative distribution route | Hosted copies of another lab's model cannot create a second canonical model |
| Partnership, acquisitions, modified models, unaudited attribution | **Hold for review** with first-party source, ownership and model-lineage evidence; never arbitrarily rewrite provider/aliases | Research-backed, explicit review decision |

- A creator may develop **non-chat AI models** (e.g., embeddings, rerankers, typed decision/System One, speech, image, video, 3D). It is a false assumption that every catalog entry is a chat-completion LLM.
- A company's direct/public API access is **not required for authorship**: open-weight model creators qualify. Inference-host pricing belongs to a distribution route, not automatically the model creator's pricing. Document model license/restrictions where applicable.
- Existing 62 YAML provider IDs and 817 model files are a **historical audit starting point**. Do not automatically remove existing records, or freeze a max count of 62. Creator eligibility audit and a compatibility migration must precede model/provider reassignments.

### First verified new creator candidate: **TypeSafe AI → Jev**

- Official company model announcement (2026-09-15): https://typesafe.ai/blog/introducing-system-one-models-and-jev
- Official Jev 1.14.0 announcement (2026-10-14): https://typesafe.ai/blog/jev-1-14
- Official API docs expose `GET /v1/models` (bearer-authenticated) and `POST /v1/systemone`: https://api.typesafe.ai/docs (OpenAPI JSON at https://api.typesafe.ai/openapi.json)
- Published price reference: https://help.typesafe.ai/articles/5187202169-how-much-does-jev-cost — verify units/time/tier at implementation, not a guaranteed universal future price.
- The **proposed canonical provider slug is `typesafe`**, not `jev`. Jev is a **System One model** for typed probabilistic judgments; do not fake chat, image generation, token output, streaming or model ID. Verify actual API ID, lifecycle, parameters, context and capabilities via primary source before creating YAML.
- **Planning issue:** [BE-17 #72](https://github.com/wihlarkop/almanac/issues/72). No new model entry is published by this documentation-only planning change.

## Expansion: stronger scraper v2 + continuously discovering eligible model developers

| Issue | Purpose | Strict dependencies | Safe parallelism |
| --- | --- | --- | --- |
| [BE-16 #71](https://github.com/wihlarkop/almanac/issues/71) | Audit 62 existing providers for original model authorship, separating first-party models from hosted catalog entries | read-only audit none; schema/model migration BE-02 + BE-10 | parallel with BE-01 and BE-04 inventory |
| [BE-17 #72](https://github.com/wihlarkop/almanac/issues/72) | Add TypeSafe/Jev after identity, ID/parameter/pricing/unit/source review; new non-chat endpoint taxonomy | BE-16, BE-02, BE-03; BE-10 for price/schema; BE-18 adapters if needed | official-doc research can start before implementation; provider-owned paths |
| [BE-18 #73](https://github.com/wihlarkop/almanac/issues/73) | Reusable provider-specific sources/adapters: public API/OpenAPI, RSS, sitemap, structured docs, optional permitted browser | BE-02, BE-03 core transport | adapter design / provider research independent, shared engine owned by one integrator |
| [BE-19 #74](https://github.com/wihlarkop/almanac/issues/74) | Typed per-field provenance, conflicting-source detection, semantic diff and review queue | BE-18, BE-02, BE-10 | evidence/diff owner; central schema single-writer |
| [BE-20 #75](https://github.com/wihlarkop/almanac/issues/75) | Discover **new model creators** using official evidence; exclude hosts-only; candidate onboarding | BE-16, BE-18, BE-19; BE-12 for any future schedule | independent read-only creator discovery immediately, publication after contracts |

**Scraper v2 conceptual flow**

```text
Candidate company or known creator
  → Verify first-party model authorship (not just an inference host)
  → Source registry (public first-party model API / OpenAPI / RSS / releases / sitemap / docs)
  → Safe bounded fetch: status-aware HTTP, rate limit, retries, ETag; optional lawful browser/Kumo
  → Provider-specific structured extraction → typed observations + field-level sources
  → Normalize model IDs, types, lifecycle, pricing units (never invent unknown values)
  → Diff against last-known-good catalog → confidence + conflict/partial failure report
  → Human review & validator → Draft catalog PR, with final independent review
```

**Higher-powered does not mean uncontrolled crawling.** Prefer precise official APIs over brittle `<code>` scanning, review JS sites only via lawful official access, use per-provider concurrency/time/byte/page budgets, respect robots/ToS, never bypass anti-bot restrictions or use unauthorized private/paid API calls. `403`, `429`, empty JS output and network failures are **source health events**, not model retirements.

**Source coverage and freshness output:** per-provider success/partial/blocked/fail; per-field evidence/time/parser source; model candidate precision, known verified IDs and unverified suggestions, missing vs free vs intentional-unpriced, first-party vs host price, lifecycle/alias drift, actionable review queue. Never auto-merge or auto-publish. Schedule source checks only after separate explicit owner authorization ([BE-12 #66](https://github.com/wihlarkop/almanac/issues/66)).

**Existing coverage cohorts BE-05..09 remain valid for the 62 **currently cataloged** organizations, subject to creator-eligibility checks.** Future verified creator onboarding is an expandable backlog, not shoehorned into old cohort totals. Cross-repo frontend [FE-12 #50](https://github.com/wihlarkop/almanac-web/issues/50) represents non-chat creator-owned models. Actual implementation uses authorized feature batches, independent provider paths/worktrees, and one final source review + owner manual acceptance at batch end.

## Operation and acceptance

[AGENTS.md](../AGENTS.md) and [parallel playbook](operations/parallel-execution.md) apply. [OPS #53](https://github.com/wihlarkop/almanac/issues/53) tracks one consolidated batch handoff, [QA #54](https://github.com/wihlarkop/almanac/issues/54) tracks one owner-run end-of-batch API/catalog acceptance. Backend tests/validation run during implementation, not on demand per owner QA. No automatic schedule, paid requests, data/public release or deploy without separate owner approval.

**Possible first bounded batch (proposal, not authorization):** BE-01 CI + BE-04 coverage inventory + BE-14 source-only performance discovery; review existing PR #49 for overlap. Follow-on: safe writer/transport/price contracts, then independently owned provider cohorts, then freshness/integration.


## Wave 5 status (2026-12-18)

- **BE-13 #67 — IN_PROGRESS:** REST API contract and developer-experience repair is authorized on codex/wave5-integrated, based on 3df04eb4054183efa908b0119280b65d12cef4f2. Official SDK generation/packaging remains out of scope. No independent ChatGPT exact-HEAD SOURCE REVIEW/GO, local build/test/API acceptance, or owner QA has occurred for Wave 5; preserve the §0C SOURCE GO gate.

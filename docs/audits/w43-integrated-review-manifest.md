# Wave 4.3 integrated review manifest

**Status:** Existing Draft PR #107; R10–R11 repairs prepared on the integrated branch; fresh independent exact-HEAD SOURCE REVIEW pending.
**Branch:** `codex/wave4-3-integrated`
**Verified base:** `d784f1c7bb5829929492981b8a451c87a8a355d6` (Wave 4.2 PR #106 on `main`).
**Scope:** creator-only refresh of all 90 provider cohorts. No catalog publication, deployment, scheduled scraping, or main merge.

## Before and after

| Catalog measure | Base | Integrated candidate | Change |
| --- | ---: | ---: | ---: |
| Provider YAMLs | 90 | 90 | 0 |
| Model YAMLs | 1,104 | 1,232 | +128 |
| Global aliases | 350 | 331 | -19 |
| Native Decision API models | 23 across 10 providers | 32 across 15 providers | +9 across 5 providers |

Static inventory confirms every one of the 1,104 baseline model paths appears in a lane receipt. The 128 new YAMLs are accounted for by exact candidate identities or source-backed API-ID/family crosswalks. A Runway spelling variant `gwm1-avatars` maps to canonical `gwm1_avatars`. Global aliases now total 331: 19 unsupported or ineligible targets were removed and three were retargeted to documented canonical successors; all 22 dispositions are in the alias receipt.

## Candidate inputs and disposition

- W41 has 1,235 classified identities. Its 685 ownership-verified entries are a subset of those 1,235, not an additional set.
- The W42 primary manifest has 1,696 candidates and 1,705 `new_model` queue entries. The nine queue-only identities are individually classified: two Jina records are held without YAML promotion, and seven malformed/request-variant Luma strings are excluded or retained as a request variant.
- The primary W42 manifest is publication-ineligible: a Deepgram follow URL escaped the allowed path and malformed Luma identifiers failed model-ID validation. The separate R08 manifest has 1,694 candidates and is also ineligible after Baidu and StepFun fetch failures. Neither staged tree was promoted.
- The six provider receipts contain 3,104 unique provider/model identities across the baseline and W41/W42 evidence. Their provider sets are disjoint and cover all 90 providers. Lane D has 644 rows / 585 unique identities because its receipt also carries the 59 exact pricing/conflict queue rows.

| Lane | Providers | Receipt rows / unique identities | Coverage |
| --- | ---: | ---: | --- |
| A | 16 | 592 / 592 | [coverage](w43-lane-a-coverage.md), [receipt](w43-lane-a-reconciliation.tsv) |
| B | 18 | 782 / 782 | [coverage](w43-lane-b-coverage.md), [receipt](w43-lane-b-reconciliation.tsv) |
| C | 8 | 554 / 554 | [coverage](w43-lane-c-coverage.md), [receipt](w43-lane-c-reconciliation.tsv) |
| D | 15 | 644 / 585 | [coverage](w43-lane-d-coverage.md), [receipt](w43-lane-d-reconciliation.tsv) |
| E | 13 | 199 / 199 | [coverage](w43-lane-e-coverage.md), [receipt](w43-lane-e-reconciliation.tsv) |
| F | 20 | 392 / 392 | [coverage](w43-lane-f-coverage.md), [receipt](w43-lane-f-reconciliation.tsv) |

## Pricing, lifecycle, ownership, and Decision API

- [Pricing reconciliation](w43-pricing-resolution.tsv) maps all 97 exact queue IDs: 67 pricing drifts and 30 conflicts. It records official-source resolutions, explicit unknown/held outcomes, exact units and tiers, and per-entry source URLs and verification dates. Deepgram Flux TTS uses separate tier/operation offer keys; the conflict collision is resolved.
- Ownership and lifecycle changes, excluded derivatives, canonical ID crosswalks, and unresolved evidence gaps are documented per provider in the lane receipts. The separate residual contract receipt records every one of the 98 hosted Validate errors from R07–R09 with its exact message, item disposition, and source or contract rule. Twenty-five lifecycle entries now use source-backed `no_documented_successor` evidence; dates remain unknown where the official sources do not publish them. The unverified generated drafts left dirty in the separate Lane D worktree were not integrated.
- The seven requested new native Decision API models are present: Gemini Decision 2, Granite Switch 4.1 30B, Kanana 2 V Decide 3B, Nemotron 3.5 Decision 8B, Guardian 1 Decider, Solar Decide, and Solar Decide Flash. R06 follow-up also repaired five existing Liquid System One records and both Respan Span-01 classifier records against first-party primitive, endpoint, modality, lifecycle, and billing evidence. Span-01 Lite's exact route remains undocumented and is left unasserted. Ordinary structured output is not counted as native Decision API.
- Lane E includes the additional Hume, LMNT, PlayHT, Suno, and Udio source pass. It records Hume Audio Decisions billing and limits, LMNT service shutdown without an unsupported date, PlayHT API lifecycle, Suno pre-v6 retirements, and unknown Udio v2 identity/lifecycle without inferring retirement from source omission.
- Global alias reconciliation removed 19 targets and retargeted three; the exact 22 item dispositions and sources are in [alias resolution](w43-alias-resolution.tsv).

## R10–R11 focused hotfix

- [R10–R11 repair receipt](w43-r10-r11-repair.md) records the lifecycle enum alignment and pricing offer identity repair. The source was reviewed from input HEAD `985431f4608474ae899337514f8722eec4569431`; the updated exact head is recorded in the existing Draft PR handoff.
- **R10 lifecycle enum:** server `ReplacementAbsenceReason` now includes `NoDocumentedSuccessor`, serialized as `no_documented_successor` and exposed through the existing generated OpenAPI derive. The docs compatibility union now contains all three reason codes and preserves the distinction between an explicit no-direct-successor mapping and no canonical successor named in reviewed sources. No model lifecycle claims were altered.
- **R11 offer identity:** `PricingOffer` now stores one optional offer-level `billing_mode`; `OfferKey` uses that field plus seller, role, route, operation and effective date boundaries. Catalog parsing and reconciliation preserve separate sync/batch, conditional and temporal offers. Legacy typed-offer deserialization promotes a single consistent component mode and rejects conflicts; canonical validation and offer comparison fail closed on component-mode conflicts. Comparison identity documentation was updated.
- **Hosted results on input HEAD `985431f4608474ae899337514f8722eec4569431` (owner-provided):** Validate #50254985635 formatting, strict Clippy, catalog validation (1,323 files), scraper registry, scraper tests (52), and server unit tests (30) passed; 80 server API tests failed during catalog loading because of the missing enum variant. Docker #50254985687 image build passed and smoke test failed. These results precede R10–R11; the updated branch's automatic workflow status was not polled.

## Final residual contract repair (R07–R09)

- [Residual repair receipt](w43-residual-contract-repair.tsv) contains exactly 98 rows, each preserving the complete hosted error text from Validate job #154951772334: R07 pricing 42, R08 official provenance 31, and R09 lifecycle/replacement 25.
- **R07 pricing (42):** repaired ByteDance (13), Z.AI (19), HeyGen (5), Xiaomi (2), Microsoft (1), Stability AI (1), and StepFun (1). Meter, direction, unit, exact decimal/denominator, region, prompt bounds, billing mode, and temporal offer identity follow the typed pricing contract. Cache storage uses `cache_storage_token_hours`/`token_hours`; video duration uses `video_seconds` with compatible minute/second units; ASR uses canonical audio-duration meters. Conditional Xiaomi, ByteDance, Z.AI, and Upstage prices remain separate offers or null legacy prices where a flat rate would mislead. GLM-5.4's published tariff and limited-time cache offer no longer conflict with stale `unpriced_reason` metadata.
- **R08 provenance (31):** corrected BFL, Xiaomi, Liquid, and xAI first-party roots and model evidence. BFL `bfl.ai`, Xiaomi `mimo.mi.com`, and xAI `docs.grok.com` are represented in provider metadata/registry. Liquid model cards cite Liquid-authored announcements and exact `LiquidAI` creator-namespace cards; no global Hugging Face trust rule was added.
- **R09 lifecycle/replacement (25):** Moonshot (15), Luma (3), Tencent (3), Amazon (2), and FishAudio (2) retain source-supported lifecycle states. Existing named successors are used only where the mapping is documented; otherwise the new narrow `no_documented_successor` reason records that reviewed sources name no canonical successor. Amazon endpoint EOL is scoped to hosted endpoints, not creator-model retirement. Unknown dates and unsupported successor claims remain absent.
- The contract compatibility changes are isolated in separate commits: one adds evidence-scoped `no_documented_successor` semantics to the model schema and catalog lifecycle validator; another makes offer-level billing mode and effective dates part of `OfferKey` identity so distinct conditional/temporal offers are not collapsed.

## Repair file and commit inventory

- The R07–R09 delta from reviewed HEAD `468fd735c18514fc59f0d0a3e205d5c1e417d670` touches 97 unique paths: 9 under `docs/`, 80 model YAMLs, 3 provider YAMLs, 1 schema, and 4 scraper files. [The exact repair file diff](https://github.com/wihlarkop/almanac/compare/468fd735c18514fc59f0d0a3e205d5c1e417d670...codex/wave4-3-integrated) shows every path.
- Contract commits: `35f1f37232d13eb01e7920344c85222e1ad56f7f` (`fix(catalog): represent sourced missing successors`) and `63f8ccfa58743d64af46e1383935d11178a4cad4` (`fix(pricing): distinguish conditional offer keys`).
- Catalog, provider provenance, pricing reconciliation, lane receipts, and roadmap integration: `f39b949076a2e3a479c825d961d9f53cc2bf82b1` (`fix(catalog): reconcile Wave 4.3 residual contracts`).

## Static checks and acceptance state

| Repair | Disposition |
| --- | --- |
| R01 schema | Full Draft-07 validation, including conditional rules, passes for all provider and model YAMLs; invalid states, enum values, modalities, capabilities, null-state companions, and numeric constraints were repaired without relaxing schemas. |
| R02 pricing | All 97 drift/conflict rows are reconciled; billing meters, directions, units, offers, and free/unknown semantics are checked. Deepgram Flux TTS collision is resolved. Offer identity preserves billing mode and effective date bounds. |
| R03 lifecycle | Lifecycle and replacement semantics are source-reviewed; named replacements and dates remain unknown where evidence is absent. Twenty-five cases now carry source-backed `no_documented_successor` evidence without inventing a replacement. |
| R04 aliases | Global inventory is reconciled: 19 removals, three evidence-backed retargets; no unsupported successor was invented. |
| R05 providers/ownership | Provider metadata and source registry parity pass; candidate ownership dispositions and exclusions are recorded in lane receipts. |
| R06 Decision API | Seven new native Decision API models and five Liquid plus two Respan existing records were cross-checked for native primitives, routes, modalities, limits, billing, and attribution. Unknown routes remain unasserted. |
| R07 billing contract | All 42 exact hosted billing errors are individually reconciled. Conditional and temporal rates remain distinct, and legacy prices are null where a flat value would misrepresent documented conditions. |
| R08 official provenance | All 31 exact hosted official-source errors are individually reconciled with first-party provider metadata and scoped model evidence; no broad source-root exemption was added. |
| R09 lifecycle/replacement | All 25 exact hosted lifecycle errors are individually reconciled. Source-backed absence is represented narrowly; no successor or date is fabricated. |
| R10 lifecycle contract | Server, serializer, generated OpenAPI, schema, validator, and client-facing documentation agree on `no_documented_successor`; the evidence meaning remains distinct from `no_direct_successor`. |
| R11 offer billing identity | Billing mode is explicit and order-independent at offer level; parsing rejects conflicting modes, validation rejects noncanonical component modes, reconciliation retains distinct modes/date windows, and comparison fails closed on invalid offers. |

- **PASS:** Full Draft-07 validation, including conditional rules, duplicate-key detection, provider/model directory identity, and provider/model schema checks across 90 provider YAMLs and 1,232 model YAMLs.
- **PASS:** Candidate inventory and reconciliation receipt completeness; all 1,104 baseline model paths are accounted for, lane ownership is disjoint across 90 providers, all 97 pricing/conflict queue IDs reconcile, and all 22 alias dispositions are recorded.
- **PASS:** Pricing state, OfferKey uniqueness, meter/unit compatibility, and source-backed direction-specific exceptions; registry/workflow parity; lifecycle/replacement rules; global alias eligibility; Decision API cross-field checks; Deepgram Flux TTS key uniqueness.
- **PASS:** Temporary whole-catalog static verifier mirrors the relevant Rust schema, pricing, provenance, lifecycle, alias, registry, and Decision API rules: **0 errors** across 90 providers, 1,232 model YAMLs, 331 aliases, and 32 native Decision API models. It reconciles all **98** exact prior hosted errors individually (42/31/25); no unexplained residual remains. The initial expanded full-catalog pass found 172 findings (142 denominator/schema errors, 13 dependent lifecycle/alias errors, 15 OfferKey collisions, one registry mismatch, and one receipt gap); each was repaired. The earlier minimal checker’s zero was a false pass because it omitted these contract rules.
- **PASS:** `git diff --check` across the committed 97-path repair delta found no whitespace errors.
- **PASS:** `cargo fmt --check`; `cargo metadata --offline --locked --format-version 1`; `cargo audit --no-fetch` using the local advisory database (1,651 advisories loaded; 333 lockfile dependencies scanned; exit 0).
- **PASS (R10–R11 source-only checks):** `cargo fmt --all -- --check`; `git diff --check`; workspace-wide source search for lifecycle enum/serialization consumers and `OfferKey` producers/consumers. These checks do not compile or execute the changed application. The prior full-catalog static mirror result applies to the integrated R07–R09 candidate, not the R10–R11 source edits.
- **WARN / retained gap:** Respan Span-01 Lite's public classifier is documented, but its model-specific endpoint route is not; that route remains unasserted. During the pre-commit full-diff check, Git also emitted 50 LF/CRLF working-copy normalization notices; they were informational and the diff check found no whitespace errors.
- **NOT RUN LOCALLY — SOURCE REVIEW PENDING:** validator execution, application build/run, Clippy, tests, Docker build/smoke, and release checks. No new automated tests were added. Hosted test and Docker results on the R10–R11 input head are listed above and are not local results.
- **NOT RUN:** owner manual API/catalog acceptance (QA #54 remains open). Publication, scheduling, deployment, and main merge were not performed.
- **Hosted CI on the prior reviewed head `468fd735c18514fc59f0d0a3e205d5c1e417d670`:** Validate #50240525315 failed with exactly 98 errors; Docker #50240525143 passed, including smoke test. Hosted formatting, strict Clippy, and dependency audit passed; existing workspace tests were skipped after validator failure. The updated branch head's automatic workflow status is not polled and is reported separately at handoff.

## Review entry points

- [Roadmap mirror](../ROADMAP.md)
- Live base and integrated branch tip are recorded in the Draft PR; this manifest is part of that exact head.
- Existing backend PR #49 is closed unmerged; Almanac Web PR #34 remains open. This batch changes catalog data and audit documents only.

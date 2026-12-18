# Wave 4.3 integrated review manifest

**Status:** Existing Draft PR #107 repaired; independent exact-HEAD SOURCE REVIEW pending.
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

Static inventory confirms every one of the 1,104 baseline model paths appears in a lane receipt. The 128 new YAMLs are accounted for by exact candidate identities or source-backed API-ID/family crosswalks. A Runway spelling variant `gwm1-avatars` maps to canonical `gwm1_avatars`; global aliases were unchanged. All 350 existing alias targets resolve.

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
- Ownership and lifecycle changes, excluded derivatives, canonical ID crosswalks, and unresolved evidence gaps are documented per provider in the lane receipts. Unsupported fields remain unknown or explicitly held. The unverified generated drafts left dirty in the separate Lane D worktree were not integrated.
- The seven requested new native Decision API models are present: Gemini Decision 2, Granite Switch 4.1 30B, Kanana 2 V Decide 3B, Nemotron 3.5 Decision 8B, Guardian 1 Decider, Solar Decide, and Solar Decide Flash. R06 follow-up also repaired five existing Liquid System One records and both Respan Span-01 classifier records against first-party primitive, endpoint, modality, lifecycle, and billing evidence. Span-01 Lite's exact route remains undocumented and is left unasserted. Ordinary structured output is not counted as native Decision API.
- Lane E includes the additional Hume, LMNT, PlayHT, Suno, and Udio source pass. It records Hume Audio Decisions billing and limits, LMNT service shutdown without an unsupported date, PlayHT API lifecycle, Suno pre-v6 retirements, and unknown Udio v2 identity/lifecycle without inferring retirement from source omission.
- Global alias reconciliation removed 19 targets and retargeted three; the exact 22 item dispositions and sources are in [alias resolution](w43-alias-resolution.tsv).

## Static checks and acceptance state

- **PASS:** Full Draft-07 validation, including conditional rules, duplicate-key detection, provider/model directory identity, and provider/model schema checks across 90 provider YAMLs and 1,232 model YAMLs.
- **PASS:** Candidate inventory and reconciliation receipt completeness; all 1,104 baseline model paths are accounted for, lane ownership is disjoint across 90 providers, all 97 pricing/conflict queue IDs reconcile, and all 22 alias dispositions are recorded.
- **PASS:** Pricing state, OfferKey uniqueness, meter/unit compatibility, and source-backed direction-specific exceptions; registry/workflow parity; lifecycle/replacement rules; global alias eligibility; Decision API cross-field checks; Deepgram Flux TTS key uniqueness.
- **PASS:** Temporary whole-catalog static verifier: **104 errors at the first repair pass; 0 errors at final pass**. The historic hosted Validate run #50106398726 reported 467 errors on the prior reviewed head; it is a separate result.
- **PASS:** git diff --check found no whitespace errors. Git emitted 77 LF/CRLF working-copy normalization notices; those are recorded as environment warnings.
- **PASS:** cargo fmt --check; cargo metadata --offline --locked --format-version 1; cargo audit --no-fetch using the local advisory database (1,651 advisories loaded; 333 lockfile dependencies scanned; exit 0).
- **WARN / retained gaps:** 25 source-backed lifecycle records still lack verified successor/absence evidence; Respan Span-01 Lite has no published model-specific endpoint route. These facts remain unknown/unasserted. The static checker reports 27 total warnings including these 26 evidence gaps and one grouped Git line-ending notice.
- **NOT RUN — SOURCE REVIEW PENDING:** validator execution, application build/run, Clippy, tests, Docker build/smoke, and release checks. No new automated tests were added.
- **NOT RUN:** owner manual API/catalog acceptance (QA #54 remains open). Publication, scheduling, deployment, and main merge were not performed.
- **Hosted CI:** prior reviewed head 7501aad75ff192de3a058af3bb4c6d083c3e21ed had Validate run #50106398726 fail with 467 errors; Docker workflow #50106398880 built the image and failed its smoke test. The repaired head will receive one status check after push; no waiting or polling.

## Review entry points

- [Roadmap mirror](../ROADMAP.md)
- Live base and integrated branch tip are recorded in the Draft PR; this manifest is part of that exact head.
- Existing backend PR #49 is closed unmerged; Almanac Web PR #34 remains open. This batch changes catalog data and audit documents only.

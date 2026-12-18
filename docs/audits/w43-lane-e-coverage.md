# Wave 4.3 Lane E coverage

- Worktree: `.worktrees/w43-lane-e`, branch `codex/w43-lane-e`
- Base: `d784f1c7bb5829929492981b8a451c87a8a355d6`; existing lane commits: `298eb6a`, `2752095`.
- Scope: audio, speech, music, and adjacent creator providers (13).
- Primary W42 manifest used for Lane E: `w42-final`, 1,696 candidate rows, publication-ineligible due to the Deepgram follow-path restriction and malformed Luma identifiers; used only as discovery input. The separate R08 retry manifest has 1,694 rows and addresses Baidu/StepFun fetch failures. Neither staged manifest was copied/promoted into the catalog.
- Lane E TSV contains the canonical union of all baseline Lane E model IDs (108 paths), current Lane E model IDs, W41 classification identities, and latest W42 manifest identities. Static path-to-receipt reconciliation confirms every baseline provider/model ID appears exactly once. It is an accounting/disposition receipt, not a claim that every unchanged field was freshly verified.
- Worker selection: GPT-6-Luna/High; runtime `RUNTIME_UNVERIFIED`.

## Counts

| Provider | Current YAMLs | Added in Lane E | Modified in Lane E | W41 rows | W42 candidates | Unique receipt identities |
|---|---:|---:|---:|---:|---:|---:|
| assemblyai | 12 | 5 | 0 | 17 | 17 | 24 |
| cartesia | 21 | 6 | 11 | 11 | 9 | 26 |
| deepgram | 36 | 1 | 7 | 1 | 1 | 36 |
| elevenlabs | 34 | 10 | 0 | 10 | 10 | 34 |
| fishaudio | 20 | 17 | 0 | 5 | 22 | 25 |
| hume | 3 | 0 | 0 | 0 | 0 | 3 |
| inworld | 6 | 2 | 2 | 5 | 2 | 9 |
| kyutai | 10 | 7 | 0 | 2 | 7 | 12 |
| lmnt | 2 | 0 | 0 | 0 | 0 | 2 |
| playht | 4 | 0 | 0 | 0 | 0 | 4 |
| suno | 4 | 0 | 0 | 0 | 0 | 4 |
| udio | 1 | 0 | 0 | 0 | 0 | 1 |
| zyphra | 14 | 11 | 0 | 16 | 14 | 19 |
| **Total** | **167** | **59** | **20** | **67** | **82** | **199** |

The candidate receipt deduplicates provider/model IDs across the three sets. Existing catalog rows are included to make coverage gaps visible. Only explicit YAML facts with source URLs/date are treated as updated; the unchanged catalog record is not implicitly re-verified.

## Evidence-backed changes

- AssemblyAI: added five first-party model records and documented separate synchronous audio-minute and real-time session-minute offers for Universal-3.6 Pro from its model/pricing article.
- Cartesia: added six dated Sonic release IDs; refreshed eleven catalog records with dated first-party model/pricing sources.
- Deepgram: added Nova-3 Pharma; refreshed seven catalog rows and made Flux TTS offer operation keys tier-specific to eliminate collisions. Prices retain per-1,000-character billing and tier names.
- ElevenLabs: added ten named first-party model records from official docs/pricing evidence.
- Fish Audio: added 17 first-party model records; selected pricing and endpoint details were updated on cited records.
- Fish Audio Speech 1.5 (`speech-1.5`) and Speech 1.6 (`speech-1.6`) are explicitly deprecated effective 2026-02-28 according to the [official deprecation page](https://docs.fish.audio/developer-guide/models-pricing/deprecations). That page names no direct successor for either identity. The [official models overview](https://docs.fish.audio/developer-guide/models-pricing/models-overview) recommends S3 Pro generally but does not identify it as their direct successor. Both records therefore retain `replacement: null` with successor status unknown; `schema/model.schema.json` only permits `replacement_absence` for retired models, so that field cannot represent this deprecated state. Counts are unchanged.
- Inworld: added two TTS-1 records and refreshed the two existing TTS-2 records. Official docs/pricing list distinct tier-specific character rates; enterprise/custom rates conflict across official pages and remain not published. Cleared unsupported 1-token capacity placeholders for TTS-2 / TTS-2 Flash; exact token context and output limits remain unknown. Their W42 queue references are unverified/unsupported observations, not new-model candidates.
- Kyutai: added seven first-party open model records.
- Zyphra: added eleven first-party Zamba/Zonos records.
- Hume: rechecked all three existing YAMLs against its current Audio Decisions docs and official retirement notice. Audio Decisions is active, launched 2026-11-02; `/v0/decisions/file` bills $0.47/M input tokens with free output, accepts 1-second to 5-minute audio, 25 MB requests, 20 `noul`/`choice`/`score` plus 5 `span` questions, and 600 requests/minute. EVI 3 and Octave TTS retirement on 2026-11-13 remains supported by Hume's official notice. No model-specific token context published.
- LMNT: official docs now state its speech-generation service has ended. The exact shutdown date, and whether `Aurora`/`Blizzard` each had distinct model-level lifecycle events, are not published. Removed unsupported Aurora release date and token capacity placeholders; preserved provider retirement with exact date unknown and recorded item-specific gaps.
- PlayHT: official API documentation remains available and lists Play3.0-mini and PlayDialog as current API models. Updated those two entries to active, with unknown model-specific rates and token capacity; official streaming docs state a 20,000-character request ceiling for Play3.0-mini. PlayDialog-turbo is documented as an engine but its lineage/rate mapping remains limited. Play 3.0 Ultra is not verified by current official model docs; its status is unknown, not retired.
- Suno: official FAQ says all models before v6 were retired on 2026-09-09. Marked the four cataloged v4/v4.5/v5/v5.5 identities retired at that date. Current first-party model family is v6.1/v6.1-wild; there is no one-to-one canonical API successor mapping. Current subscription and MCP-beta usage is credit-based; no model-level developer tariff is published. Removed unsupported token-limit placeholders.
- Udio: first-party help documents v1/v1.5 and consumer credit plans, but no exact `udio-v2` ID or lifecycle. Set that identity/status to unknown rather than inferring retirement from omission. Downloads are disabled during the UMG transition; that is not model-retirement evidence. Removed unsupported release date and token placeholders.
- W41 and W42 candidate audits contain zero candidate rows for Hume, LMNT, PlayHT, Suno, and Udio. No new models were added for those five providers.
- W42 queue contained 26 Lane E pricing-drift rows, one conflict, one source-stale row, and other source observations. The TSV carries queue categories per model; unsupported/drift entries were not bulk-copied into trusted YAML.
- No native Decision API using typed `noul`/`choice`/`score` primitives was verified in the reviewed first-party audio API surfaces. This does not classify ordinary speech/audio APIs as Decision APIs.
- No global alias changes recorded. Replacement/lifecycle remains unknown except where model YAML records a cited value.

## Gaps and verification

- The primary W42 manifest used here is `w42-final` (1,696 rows) and is publication-ineligible because of the Deepgram follow-path restriction and malformed Luma identifiers. The separate R08 retry has 1,694 rows addressing Baidu and StepFun fetch failures. Lane E uses the primary manifest for item accounting only; neither manifest is eligible for direct promotion.
- Many unchanged context/output token limits may not be meaningful for audio endpoints. Only unsupported placeholders in the five-provider follow-up were cleared; the remaining audio models retain values unless an exact first-party source justified a change. See per-model gaps in the TSV.
- The official source coverage and remaining item-level gaps for the five additional providers are recorded in the Lane E TSV. These updates validate only the fields named in each evidence note; they do not imply that unrelated unchanged metadata was refreshed.
- No YAML schema validator, build, tests, or application execution was run. `git diff --check` is the permitted whitespace check.
- Manual API/catalog acceptance: NOT RUN.

## Final residual contract repair (2026-12-18)

R09 reconciled two Fish Audio lifecycle errors. The Speech 1.5/1.6 source review names no canonical successor; lifecycle status is preserved, replacement stays null, and source-backed `no_documented_successor` evidence is recorded without inventing dates. Exact hosted messages and source references are in the [R07–R09 residual receipt](w43-residual-contract-repair.tsv).

## Pricing direction follow-up (2026-12-18)

- AssemblyAI TTS character billing is on supplied input text. The current official tariff publishes $15 per 1M characters for TTS-1.1; the current source does not publish a model-specific rate for TTS-1, which remains pricing-unknown rather than inheriting TTS-1.1's rate. The per-minute figure is an estimate and is not represented as a second independent tariff. Source: [AssemblyAI pricing](https://www.assemblyai.com/pricing).

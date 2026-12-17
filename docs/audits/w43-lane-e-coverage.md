# Wave 4.3 Lane E coverage

- Worktree: `.worktrees/w43-lane-e`, branch `codex/w43-lane-e`
- Base: `d784f1c7bb5829929492981b8a451c87a8a355d6`; existing lane commits: `298eb6a`, `2752095`.
- Scope: audio, speech, music, and adjacent creator providers (13).
- W42 latest manifest: 1,696 candidate rows total, publication-ineligible; used only as discovery input.
- Lane E TSV contains canonical union of current Lane E YAML identities, W41 classification identities, and latest W42 manifest identities. It is an accounting/disposition receipt, not a claim that every unchanged field was freshly verified.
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
| inworld | 6 | 2 | 2 | 5 | 2 | 7 |
| kyutai | 10 | 7 | 0 | 2 | 7 | 12 |
| lmnt | 2 | 0 | 0 | 0 | 0 | 2 |
| playht | 4 | 0 | 0 | 0 | 0 | 4 |
| suno | 4 | 0 | 0 | 0 | 0 | 4 |
| udio | 1 | 0 | 0 | 0 | 0 | 1 |
| zyphra | 14 | 11 | 0 | 16 | 14 | 19 |
| **Total** | **167** | **59** | **20** | **67** | **82** | **197** |

The candidate receipt deduplicates provider/model IDs across the three sets. Existing catalog rows are included to make coverage gaps visible. Only explicit YAML facts with source URLs/date are treated as updated; the unchanged catalog record is not implicitly re-verified.

## Evidence-backed changes

- AssemblyAI: added five first-party model records and documented separate synchronous audio-minute and real-time session-minute offers for Universal-3.6 Pro from its model/pricing article.
- Cartesia: added six dated Sonic release IDs; refreshed eleven catalog records with dated first-party model/pricing sources.
- Deepgram: added Nova-3 Pharma; refreshed seven catalog rows and made Flux TTS offer operation keys tier-specific to eliminate collisions. Prices retain per-1,000-character billing and tier names.
- ElevenLabs: added ten named first-party model records from official docs/pricing evidence.
- Fish Audio: added 17 first-party model records; selected pricing and endpoint details were updated on cited records.
- Inworld: added two TTS records and refreshed two existing TTS-2 records with explicit offer separation/pricing semantics.
- Kyutai: added seven first-party open model records.
- Zyphra: added eleven first-party Zamba/Zonos records.
- Hume, LMNT, PlayHT, Suno, and Udio: no YAML changes in the lane; current records are accounted for, but fields were not broadly reverified in this pass.
- W42 queue contained 26 Lane E pricing-drift rows, one conflict, one source-stale row, and other source observations. The TSV carries queue categories per model; unsupported/drift entries were not bulk-copied into trusted YAML.
- No native Decision API using typed `noul`/`choice`/`score` primitives was verified in the reviewed first-party audio API surfaces. This does not classify ordinary speech/audio APIs as Decision APIs.
- No global alias changes recorded. Replacement/lifecycle remains unknown except where model YAML records a cited value.

## Gaps and verification

- The W42 run failed publication eligibility because of Baidu and StepFun source failures; Lane E used its manifest only for candidate discovery.
- Many unchanged context/output token limits may not be meaningful for audio endpoints. This lane receipt does not infer or rewrite them without exact first-party support; see the per-model YAML/source references and unresolved gaps in the TSV.
- Existing records for Hume, LMNT, PlayHT, Suno, and Udio were not refreshed in this lane. Their presence in the coverage table is not a claim of current field validation.
- No YAML schema validator, build, tests, or application execution was run. `git diff --check` is the permitted whitespace check.
- Manual API/catalog acceptance: NOT RUN.

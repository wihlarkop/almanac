# Wave 4 Provider Coverage, Baseline Inventory & Ownership Audit (`w4-provider-coverage-and-ownership`)

> Updated: **2026-12-17** (Wave 4 integrated candidate `codex/wave4-integrated` based on `main` `8d708c42d1ab3be1626f1b60e1f14a3684531af0`).
> **Total cataloged providers:** **90** (**82** custom registrations + **0** generic registrations + **8** unregistered).
> **Verification discipline (`AGENTS.md` §0C / Wave 4 §6):**
> - **W4-01 Live Baseline (unchanged `main` `8d708c42`):** **EXECUTED** (`exit=3`, `126.585s`, `1,118` observations across `78` previously runnable registrations).
> - **Post-repair Workspace Build & Consolidated Live Acceptance:** **`NOT RUN — SOURCE REVIEW PENDING`** (awaiting fresh exact-HEAD `SOURCE GO` from independent ChatGPT reviewer before compiling or executing changed binaries).

---

## 1. W4-01 Live Baseline vs Wave 4 Pre-Verification Disposition Summary

| Metric / Disposition | W4-01 Baseline (`main` `8d708c42`) | Wave 4 Integrated Source (`codex/wave4-integrated`) | Notes |
| --- | ---: | ---: | --- |
| **Total providers** | `90` | `90` | Baseline verified from YAML count |
| **Models in catalog** | `1,107` | `1,104` | `-5` Deepgram Whisper removals, `+1` `hume/audio-decisions`, `+1` `typesafe/jev-1.16.0` |
| **Aliases in `aliases.yaml`** | `353` | `350` | Removed stale aliases targeting retired `hume-evi-3` & `yi-*`; added `jev-preview -> jev-1.16.0` |
| **Decision API models** | `21` (`9` providers) | `23` (`10` providers) | Added `hume/audio-decisions` + `typesafe/jev-1.16.0` |
| **Custom registrations** | `76` | `82` | `+5` W4-03 (`cognition`, `hume`, `iflytek`, `sensetime`, `synthesia`), `+1` W4-04 (`yi`) |
| **Generic registrations (`SIMPLE_PROVIDERS`)** | `2` | `0` | `yi` -> `YiSpider`; `inflection` -> `unregistered` (`UNSUPPORTED`) |
| **Unregistered providers** | `12` | `8` | `haiper`, `inflection`, `kling`, `lmnt`, `playht`, `reve`, `suno`, `udio` |
| Baseline `complete` | `27` | `PENDING_POST_GO` | Re-test after SOURCE GO |
| Baseline `partial` | `20` | `PENDING_POST_GO` | Re-test after SOURCE GO |
| Baseline `no_discovery` | `22` | `PENDING_POST_GO` | Re-test after SOURCE GO |
| Baseline `blocked` | `6` | `PENDING_POST_GO` | Re-test after SOURCE GO |
| Baseline `failed` | `3` | `PENDING_POST_GO` | `adobe` (404), `inflection` (DNS NXDOMAIN), `naver` (DNS NXDOMAIN) |

---

## 2. W4-03 / W4-04 / W4-05 Provider Disposition Decisions

### W4-03 Investigated Missing Providers (`8` target providers)

| Provider | Registration | Source Strategy & Evidence | Honest Status |
| --- | --- | --- | --- |
| `cognition` | `custom` (`CognitionSpider`) | Public GitHub/Dev docs/HF `cognitionai` + SWE-1 family pages (`docs.devin.ai` / `cognition.ai/blog`) | Ready for post-GO live verification |
| `hume` | `custom` + v2 | Official `dev.hume.ai` `.md` docs (`HumeAudioDecisionsAdapter` typed Decision API + `billing.md` + `limits-and-errors.md` + `retired-voice-apis.md` changelog); notes Nov 13, 2026 Octave/EVI retirement | Ready for post-GO live verification |
| `iflytek` | `custom` (`IFlyTekSpider`) | Public `xfyun.cn` Spark docs + HF `iflytek` JSON API | Ready for post-GO live verification |
| `sensetime` | `custom` (`SenseTimeSpider`) | Official `platform.sensenova.cn` / SenseTime HF `sensetime` & `SenseNova` public endpoints | Ready for post-GO live verification |
| `synthesia` | `custom` (`SynthesiaSpider`) | Official `docs.synthesia.io` / developer reference Markdown & docs pages | Ready for post-GO live verification |
| `kling` | `none` | Probed `kling.ai/document-api/...`: pure client-side React SPA (`LEN=364` HTML shell; CDN i18n bundles only; no public unauthenticated model-list API) | `BLOCKED` (JS-SPA; no headless browser per §5) |
| `suno` | `none` | Consumer product only; no first-party developer model-list endpoint or unauthenticated API docs | `UNSUPPORTED` |
| `udio` | `none` | Consumer product only; no first-party developer model-list endpoint or unauthenticated API docs | `UNSUPPORTED` |

### W4-04 Generic Provider Disposition

- **`yi` (01.AI):** Promoted from `SIMPLE_PROVIDERS` to `YiSpider` (`custom`), querying 01.AI's public developer docs / HF `01-ai` open-weight repo while flagging hosted platform retirement (`2026-09-03`).
- **`inflection` (Inflection AI):** Removed from `SIMPLE_PROVIDERS` -> `registration: "none"`. `developers.inflection.ai` returns DNS NXDOMAIN (`public PAYG API discontinued`), `inflection.ai/sitemap.xml` exposes marketing/legal/labs URLs with zero `inflection-3-*` model specs, and Hugging Face (`Inflection-AI`, `inflection`) returns `[]`. Historical catalog YAMLs (`inflection-3-pi`, `inflection-3-productivity`) remain `active` with `pricing_state: not_published`.

### W4-05 Discontinued & Historical Providers (`4` providers)

| Provider | Catalog State | Disposition | Provenance Summary |
| --- | --- | --- | --- |
| `lmnt` | `retired` (`aurora`, etc.) | Unregistered (`DISCONTINUED`) | First-party API discontinued; `replacement_absence.reason_code: "provider_discontinued"` (no fabricated date) |
| `playht` | `retired` (`play-3.0-mini`, etc.) | Unregistered (`DISCONTINUED`) | API shut down Dec 31, 2025 (`effective_date: "2025-12-31"`, `provider_discontinued`) |
| `reve` | `retired` (`reve-image-1.0`) | Unregistered (`DISCONTINUED`) | Shut down Sep 27, 2026 (`no_direct_successor`); `pricing_state: "not_applicable"` added |
| `haiper` | `unknown` (`haiper-video-2`) | Unregistered (`UNSUPPORTED`) | Consumer app closed Feb 2025; model continuity unknown (`has_replacement_absence: false`) |

---

## 3. W4-06 Creator-Only Ownership & Catalog Integrity Changes

1. **Removed Deepgram-hosted OpenAI Whisper models (`5` files deleted):** `models/deepgram/whisper-{tiny,base,small,medium,large}.yaml` removed per creator-only policy (`whisper-*` authored by OpenAI, already cataloged under `openai/`), and `deepgram.rs` excludes `whisper*` observations.
2. **Retired discontinued Hume Octave / EVI APIs & added Audio Decisions API:** `models/hume/{hume-evi-3,octave-tts-2}.yaml` set to `retired` (`sunset_date: 2026-11-13`, `replacement_absence: provider_discontinued`); removed broken alias `hume-evi-3`; added `models/hume/audio-decisions.yaml` (`POST /v0/decisions/file`, `endpoint_family: decisions`, `primitives: [noul, choice, score, span]`).
3. **Updated TypeSafe AI Jev catalog:** Added `models/typesafe/jev-1.16.0.yaml` (`2026-12-16` release, `pricing: null` legacy field with time-bounded `pricing_offers`: introductory `$0.021/Mtok` `2026-12-16`..`2026-12-31` + standard `$0.042/Mtok` from `2027-01-01`, `jev-preview` alias); verified `jev-1.13.0.yaml` (`status: active`, `context_window: 65536`, vision support).
4. **Updated 01.AI (Yi) API sunset status:** Marked hosted PAYG models (`yi-large`, `yi-lightning`, `yi-lightning-lite`, `yi-medium`, `yi-spark`, `yi-vision`) `retired` (`sunset_date: 2026-09-03`, `replacement_absence: provider_discontinued`) and removed broken `yi-*` aliases. Open-weight Yi models on HF remain untouched in discovery scope.
5. **Backfilled `pricing_state` / `unpriced_reason` across 36 `pricing: null` YAMLs:** Eliminated silent unannotated `pricing: null` entries across `baidu`, `cohere`, `google`, `meta`, `microsoft`, `moonshot`, `tencent`, `upstage`, `writer`, and `xai`.
6. **W4-07 Decision API verification fixes:**
   - Added `"span"` to `schema/model.schema.json` `decision_api.primitives` enum, `scraper/src/writer.rs` `ALLOWED_PRIMITIVES`, and `docs/contracts/w3-decision-api-and-web-compat.md`.
   - Fixed `microsoft/microsoft-decision-1*.yaml` capabilities, `inception/mercury-decide.yaml` & `perplexity/pplx-decider*.yaml` `pricing_offers` modality/routes and `decision_api.sources`.
   - Updated `TypeSafePublicApiAdapter` to extract from active `docs.typesafe.ai/models.md`, `changelog.md`, and `api.typesafe.ai/openapi.json` without emitting static `Unsupported` source errors.
   - Normalized `amazon.rs` to strip `"amazon."` from first-party Bedrock IDs (`amazon.nova-*`, `amazon.titan-*`) so scraped IDs match canonical `models/amazon/*.yaml`.

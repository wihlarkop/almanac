# Wave 4.1 Candidate Quality, Precision Repairs & Operational Readiness Audit

> Updated: **2026-12-17** (`codex/wave4-1` based on merged `main` `9c854b426b09c07847390f0ced76f0329bc9af1f`).
> **Post-repair verification discipline (`AGENTS.md` §0C):** Code changes in Wave 4.1 are pending independent exact-HEAD `SOURCE GO` prior to compilation, Clippy, tests, validator, and consolidated live scraping.

---

## 1. W4.1-04 Classification of the 1,388 Wave 4 `new_model` Candidates

All **1,388** `new_model` entries captured in the merged Wave 4 final review queue (`run_id: wave4-final`, base digest `catalog-sha256:ba88ff7c0868e733e43eeee9a1fbc49b588b62e86a303905014c96d520918d5c`) were audited without auto-publishing any candidate YAML files. Full per-item triage rows (`provider`, `model_id`, `classification`, `confidence`, `source_url`) are preserved in [w4-1-candidate-classification.tsv](w4-1-candidate-classification.tsv):

| Audit Category | Count | Share | Concrete Examples & Triage Action |
| --- | ---: | ---: | --- |
| **Verified first-party structured candidates** | `5` | `0.4%` | `google/gemini-4-live-translate`, `google/gemini-live-1`, `mistral/magistral-medium`, `mistral/magistral-small`, `mistral/voxtral-mini-transcribe-3-0` (retain for human-reviewed onboarding) |
| **Duplicate / alias overlaps** | `21` | `1.5%` | `anthropic/claude-opus-4-5` & `anthropic/claude-sonnet-4-5` (undated IDs corresponding to `claude-opus-4-5-20251101` & `claude-sonnet-4-5-20250929`), `claude-1.0`..`1.2`, `cohere/c4ai-*`, `meta/meta-llama-*` |
| **Packaging / quant / runtime / training variants** | `333` | `24.0%` | Hugging Face weights with `-hf`, `-paddle`, `-pt`, `-bnb`, `-dspark`, `-diffusers`, `-amdnpu`, `_amdgpu`, `-ic-lora-*`, `-candle`, `-nfe*`, `-4bits`, `-8bits`, `-16bit`, `-base`, `-preview`; Wave 4.1 expands `hf.rs` packaging filters to suppress non-canonical packaging artifacts |
| **Extraction artifacts** | `25` | `1.8%` | Trailing-dot prose tokens (`minimax/minimax-h3-image.`, `zai/glm-5.`, `zai/glm-5.3.`), tutorial/doc slugs (`adobe/firefly-api-generate-images-tutorial`, `assemblyai/*-mdx`, `assemblyai/assemblyai-esp32`, `assemblyai/assemblyai-fff14a6f`, `assemblyai/assemblyai-sagemaker*`), tooling names (`ideogram/ideogram-cli`, `inworld/inworld-mcp`, `openai/gpt-5.4-class`, `tripo/tripo-generated`, `kyutai/moshi-artifacts`); eliminated via `doc_page.rs` + spider filters |
| **Insufficient evidence — docs candidate-discovery only** | `211` | `15.2%` | Legacy spider discoveries from official doc pages (`confidence: unknown`; missing pricing/lifecycle/specs; retain in review queue for manual verification) |
| **Insufficient evidence — Hugging Face slug-only** | `793` | `57.1%` | Raw first-party HF repos (e.g., `internlm`, `alibaba`, `deepseek`, `sensetime`, `tii`, `baai`, `zai`) needing human review for creator originality (e.g., excluding derivative finetunes like `iFlytekOpenSource/Domux` on Gemma-4 or verifying lineage such as `sensetime/sensenova-si-1.1-bagel-7b-mot`) |
| **Total** | **`1,388`** | **`100.0%`** | Zero candidates auto-published |

---

## 2. Decision API Preservation (`23` Models Across `10` Providers)

All **23** native Decision API catalog entries across **10** providers remain cleanly separated from standard generative LLMs:
- **TypeSafe AI (`typesafe`):** `jev-1.13.0`, `jev-1.14.0`, `jev-1.16.0` (`endpoint_family: decisions`, `decision_api.native: true`, `System One`, `POST /v1/systemone`, primitives `[noul, choice, score, box]`, preserving `jev-1.16.0` time-bounded offers).
- **Hume AI (`hume`):** `audio-decisions` (`POST /v0/decisions/file`, `endpoint_family: decisions`, primitives `[noul, choice, score, span]`, retired `hume-evi-3` & `octave-tts-2` preserved separately).
- **Other verified Decision API creators:** `cloudflare`, `google`, `inception`, `liquid`, `microsoft`, `openai` (`gpt-6-luna` dual-use), `perplexity`, and `respan`.

---

## 3. W4.1-01 / W4.1-02 / W4.1-03 Summary of Changes

1. **iFLYTEK gzip transport & Spark open-weights (`Cargo.toml`, `iflytek.rs`):** Enabled `reqwest` `"gzip"` feature (`Cargo.lock` resolved cleanly using locked crates) because `www.xfyun.cn/doc/spark/Web.html` stalls uncompressed (`15s` decode failure) while returning valid HTML in ~`1.8s` with `Accept-Encoding: gzip`; added verified `XHToken` Spark-X HF source while excluding `iFlytekOpenSource/Domux` (Gemma-4 finetune).
2. **Hume retired voice API extraction (`hume.rs`, `feeds.rs`):** Set `max_follow_urls: 0` on `FollowLinkPolicy::None` sources (`hume_retired_voice_apis`, `anthropic_docs_deprecations`) and prevented `analyze_sections` from collecting/warning on follow URLs when `FollowLinkPolicy::None`; extracted verified retired observations for `octave-tts-2` and `hume-evi-3` (`2026-11-13`) from `retired-voice-apis.md`.
3. **Mistral & MiniMax bounded budget fixes (`engine.rs`, `minimax.rs`):** Raised bounded `CrawlLimits::default()` (`max_requests: 80`, `max_pages: 48`) so `mistral_docs_llms_index` (`36` fetches) completes cleanly; prioritized MiniMax HF API ahead of a tighter 10-page `.md` doc crawl.
4. **Anthropic deprecation lifecycle & replacement evidence (`feeds.rs`, `models/anthropic/`):**
   - Removed `"sunset date"` from scheduled deprecation keywords, prioritized completed retirement evidence before generic schedule phrases when not negated, resolved scheduled/effective/completed statements against actual dates, excluded pipe-table rows owned by other models and prose replacement clauses when deriving lifecycle for replacement models, removed unsafe single-table-row fallback in favor of explicit exact or dated/undated (`<id>-YYYYMMDD`) alias matching, and preserved case in table cells.
   - Updated [claude-opus-4-5-20251101.yaml](../../models/anthropic/claude-opus-4-5-20251101.yaml), [claude-sonnet-4-5-20250929.yaml](../../models/anthropic/claude-sonnet-4-5-20250929.yaml), and the remaining historical/retired Anthropic records (`claude-opus-4-1-20250805`, `claude-opus-4-20250514`, `claude-sonnet-4-20250514`, `claude-3-7-sonnet-20250219`, `claude-3-haiku-20240307`, `claude-3-5-haiku-20241022`, `claude-3-5-sonnet-20240620`, `claude-3-5-sonnet-20241022`, `claude-3-opus-20240229`, `claude-3-sonnet-20240229`, `claude-2.0`, `claude-2.1`, `claude-1.3`, `claude-instant-1.0`..`1.2`) against live official Anthropic deprecations docs.
5. **Actionable partial, pricing & `no_discovery` providers (`W4.1-01`, `W4.1-02` & `W4.1-03`):**
   - Updated doc URLs to live `.md` / API endpoints for `cohere`, `perplexity`, `reka`, `stepfun`, `writer`, `xai`, `ai21`, `zai`, `meta`, `leonardo`, `naver`, `pika` (`api.dev.pika.art/catalog/apis` filtered strictly to `vendor == "pika"`), and `vidu` (`platform.vidu.com/docs/overview/model-map` + `vidu-q3`/`vidu-q4-preview` pages; accepting documented canonical undelimited `viduq*` IDs alongside delimited `viduq*`/`vidu-<digit>*` IDs without weakening global filters).
   - Preserved official pricing documentation URLs in `cohere`, `perplexity` (`/docs/getting-started/pricing.md`), `reka` (`/pricing.md`), and `ai21` (`https://www.ai21.com/pricing/`) so partial coverage is not artificially inflated into complete coverage.
   - Removed `-streaming`, `-generated`, and `-class` from global `doc_page.rs` `ARTIFACT_SUFFIXES` (keeping provider-scoped checks in `assemblyai.rs`, `tripo.rs`, and `openai.rs`) so cataloged `assemblyai/universal-streaming` is preserved.
   - Recorded `pixverse` honestly as unregistered `UNSUPPORTED` (`docs.pixverse.ai` is a client-side Notion SPA and `platform.pixverse.ai` is a React SPA with no unauthenticated public model API/docs; `81` custom + `0` generic + `9` unregistered).

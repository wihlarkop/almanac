# Wave 4.3 Lane B reconciliation — partial, source-backed

Base: `d784f1c7bb5829929492981b8a451c87a8a355d6`; branch `codex/w43-lane-b`. The receipt has 782 exact provider/model identities from 18 Lane B providers: 229 baseline model records, 475 latest W42 candidates, and 402 prior rows (324 W42/W41 overlaps; 151 latest-only at the pre-change baseline). The Lane B worktree now has 264 model YAMLs (229 baseline records plus 35 source-backed additions across the provider slices). New current API routes are represented through item-level candidate mappings; the 782 baseline identities remain unique.

W42 final is publication-ineligible and based on `10752418d5d036f1d82fe49ec3dd555b818a7bb1`; it is used only as a lead. R08 has Baidu and StepFun fetch failures. No staged YAML was copied. Queue checks found Lane B candidate evidence marked legacy `unverified_candidate`/unknown; 1,518 Lane B pricing queue entries provided no price observations and no explicit Lane B rows in the reported 67 drifts/30 conflicts were found. Provider price dimensions were reviewed on official Upstage and selected Alibaba pages; other models remain unresolved rather than normalized or inferred.

## Disposition counts

- `BLOCKED_UNVERIFIED_EXACT_IDENTITY`: 6
- `BLOCKED_UNVERIFIED_NO_PROMOTION`: 62
- `EXCLUDED_API_HOSTNAME_OR_EXTRACTION_ARTIFACT`: 1
- `EXCLUDED_BASE_CHECKPOINT_VARIANT`: 7
- `EXCLUDED_BY_PRIOR_AUDIT_DISPOSITION`: 20
- `EXCLUDED_CREATOR_CHECKPOINT_VARIANT_NOT_SEPARATE_CURRENT_API`: 3
- `EXCLUDED_EXTRACTION_ARTIFACT`: 1
- `EXCLUDED_HOSTED_THIRD_PARTY_DERIVATIVE_OR_VARIANT_RECHECKED`: 22
- `EXCLUDED_IDENTICAL_INTERMEDIATE_CHECKPOINT`: 1
- `EXCLUDED_NONCANONICAL_ID`: 1
- `EXCLUDED_NONFIRSTPARTY_BASE_CHECKPOINT_VARIANT`: 4
- `EXCLUDED_NOT_DISTINCT_MODEL`: 2
- `EXCLUDED_PACKAGING_VARIANT`: 2
- `EXCLUDED_PRIOR_ARTIFACT_OR_VARIANT_RECHECKED`: 5
- `EXCLUDED_PRIOR_VERIFIED_PACKAGING_VARIANT`: 1
- `EXCLUDED_RETIRED`: 1
- `EXCLUDED_RETIRED_FUNCTION_CALL_MODEL`: 1
- `EXCLUDED_RETIRED_NONCANONICAL_FAMILY`: 1
- `EXCLUDED_RETIRED_PROVIDER_API_MODEL`: 2
- `EXCLUDED_RETIRED_TRANSLATION_API`: 1
- `EXCLUDED_SUPPORTING_CODEC_COMPONENT`: 1
- `EXCLUDED_THIRD_PARTY_BASE_DERIVATIVE`: 7
- `EXCLUDED_THIRD_PARTY_DERIVATIVE`: 1
- `EXCLUDED_UNAVAILABLE`: 1
- `EXCLUDED_VARIANT_DERIVATIVE_OR_ARTIFACT`: 12
- `EXISTING_CURRENT_PRODUCT_LISTING_API_ROUTE_AND_PRICE_GAP`: 3
- `EXISTING_DEPRECATED_LEGACY_API_RETAINED_NO_SUNSET`: 1
- `EXISTING_DEPRECATED_OFFICIAL_LIST_NO_SUNSET_DATE`: 13
- `EXISTING_DEPRECATION_ANNOUNCED_NO_SUNSET_YET`: 3
- `EXISTING_FIRST_PARTY_CHECKPOINT_RETAINED_FIELD_GAPS`: 3
- `EXISTING_FIRST_PARTY_OPEN_WEIGHT_RETAINED`: 8
- `EXISTING_PRESERVED_CURRENT_ROUTE_UNCONFIRMED`: 10
- `EXISTING_PRESERVED_EXACT_CURRENT_ROUTE_UNVERIFIED`: 2
- `EXISTING_REFRESHED`: 20
- `EXISTING_REFRESHED_CURRENT`: 7
- `EXISTING_REFRESHED_CURRENT_MODEL_API_PRICE_DIMENSIONS_REVIEWED`: 2
- `EXISTING_REFRESHED_CURRENT_OFFICIAL_API_ID_AND_PRICING`: 2
- `EXISTING_REFRESHED_CURRENT_OFFICIAL_MODEL_MATRIX_PRICE_GAP`: 3
- `EXISTING_REFRESHED_CURRENT_OFFICIAL_VIDEO_API_PRICE_GAP`: 3
- `EXISTING_REFRESHED_OFFICIAL_MODEL_API_SPECS`: 3
- `EXISTING_REFRESHED_OFFICIAL_SOURCE`: 32
- `EXISTING_REFRESHED_OFFICIAL_SOURCE_AND_GAPS`: 7
- `EXISTING_REFRESHED_RETIRED`: 16
- `EXISTING_RETAINED_CURRENT_TOKENPLAN_ROUTE_NOT_LISTED_NO_RETIREMENT`: 3
- `EXISTING_RETAINED_LEGACY_ROUTE_LIFECYCLE_AND_PRICE_GAP`: 18
- `EXISTING_RETAINED_LIFECYCLE_CONFLICT_NO_EXACT_NOTICE`: 4
- `EXISTING_RETAINED_NO_UNSUPPORTED_MUTATION`: 66
- `HELD_CURRENT_FIRST_PARTY_API_ID_PUBLIC_PRICE_OR_FIELDS_GAP`: 5
- `HELD_EXACT_ID_NOT_IN_CURRENT_MODEL_CATALOG`: 2
- `HELD_FIRST_PARTY_IDENTITY_CURRENT_API_ROUTE_AND_TERMS_UNVERIFIED`: 10
- `HELD_FIRST_PARTY_MODEL_CARD_NO_EXACT_HOSTED_API_METADATA`: 6
- `HELD_FIRST_PARTY_MODEL_CARD_NO_TOKENPLAN_API_OR_TERMS`: 20
- `HELD_FIRST_PARTY_OPEN_WEIGHT_MODEL_NO_SEPARATE_CURRENT_API_ID`: 21
- `HELD_FIRST_PARTY_OPEN_WEIGHT_NO_CURRENT_EXACT_API_ROUTE`: 10
- `HELD_FIRST_PARTY_RESEARCH_CHECKPOINT_API_AND_CURRENT_SPECS_UNVERIFIED`: 6
- `HELD_FIRST_PARTY_RESEARCH_CHECKPOINT_API_AND_SPECS_UNVERIFIED`: 11
- `HELD_FIRST_PARTY_RESEARCH_MODEL_CURRENT_ROUTE_UNVERIFIED`: 8
- `HELD_LEGACY_API_LABEL_CANONICAL_ROUTE_UNRESOLVED`: 4
- `HELD_LEGACY_ID_CURRENT_CANONICAL_MAPPING_UNRESOLVED`: 1
- `HELD_OFFICIAL_GALLERY_MODEL_API_ID_NOT_IN_CURRENT_ALLOWLIST`: 1
- `HELD_OPEN_WEIGHT_CHECKPOINT_API_ID_UNRESOLVED`: 6
- `HELD_RESEARCH_VARIANT_API_ID_UNVERIFIED`: 2
- `HELD_VERIFIED_FIRST_PARTY_OPEN_WEIGHT_MODEL_METADATA_GAP`: 16
- `HELD_VERIFIED_FIRST_PARTY_OPEN_WEIGHT_MODEL_METADATA_REVIEW`: 27
- `HELD_VERIFIED_FIRST_PARTY_OPEN_WEIGHT_MODEL_ROUTE_OR_SPEC_GAP`: 19
- `MAP_OR_EXCLUDE_NONCANONICAL`: 2
- `NEW_MODEL_VERIFIED_ADDED`: 7
- `PROMOTED_CURRENT_FIRST_PARTY_API_MODEL`: 16
- `PROMOTED_CURRENT_FIRST_PARTY_MODEL_WITH_API_PRICE`: 1
- `PROMOTED_CURRENT_FIRST_PARTY_MULTIMODAL_API_MODEL`: 1
- `PROMOTED_CURRENT_FIRST_PARTY_OPEN_WEIGHT_MODEL`: 1
- `PROMOTED_NATIVE_FIRST_PARTY_DECISION_MODEL`: 1
- `PROMOTED_SOURCE_VERIFIED_FIRST_PARTY_API_MODEL`: 1
- `PROMOTED_VERSIONED_OFFICIAL_API_ID_ALIAS_PROPOSAL`: 1
- `VERIFIED_API_ID_HELD_CURRENT_ROUTE_AND_METADATA_GAPS`: 1
- `VERIFIED_CANDIDATE_HELD_FOR_HUMAN_REVIEW`: 92
- `VERIFIED_CURRENT_API_ID_ALIAS_PROPOSAL`: 26
- `VERIFIED_DUPLICATE_API_ALIAS_PROPOSAL`: 1
- `VERIFIED_FIRST_PARTY_API_ID_HELD_ROUTE_SPEC_LIFECYCLE_GAPS`: 11
- `VERIFIED_FIRST_PARTY_CHECKPOINT_HELD_ROUTE_AND_VARIANT_SCOPE`: 13
- `VERIFIED_FIRST_PARTY_OPEN_WEIGHT_HELD_API_AND_FIELD_GAPS`: 22
- `VERIFIED_FIRST_PARTY_OPEN_WEIGHT_HELD_NO_EXACT_HOSTED_ROUTE`: 11
- `VERIFIED_LEGACY_MODEL_RETIRED_NO_PROMOTION`: 1
- `VERIFIED_MODEL_FAMILY_ALIAS_PROPOSAL`: 1
- `VERIFIED_OFFICIAL_TTS_MODE_NOT_SEPARATE_MODEL`: 2
The TSV retains one row per identity with exact candidate flags, prior classification/confidence/source, current path, alias observations, explicit verification state, disposition and rationale. W41 source-backed ownership dispositions are carry-forward, not fresh W43 fetches. Alias proposals remain in the receipt; `aliases.yaml` is unchanged.

## Catalog changes

- 35 model YAMLs were added beyond the 229-record baseline across the completed provider slices. The first Alibaba/Upstage slice added 7: `qwen-deep-research`, `qwen3.7-text-embedding`, `qwen3-rerank`, `solar-decide`, `solar-decide-flash`, `solar-mini-4-260922`, and `solar-mini-4-5-261203`. Later slices added the documented Tencent/Xiaomi, ByteDance/Z.AI, iFlytek/Kakao/LG/Meituan, and Moonshot records; see each slice below.
- 11 existing records refreshed: Baidu ERNIE 5.5 Flash Preview max output corrected to 1,000,000; Upstage document services pricing, Embedding 1 lifecycle/replacements, Embedding 2 context/pricing, Solar Pro 3 retirement/replacement, Solar Pro 4 limits/prices.
- No catalog YAML deletion or global alias edit. `ernie-light-dt` candidate is not promoted because official ID is `ernie-light-dt-1.0`. StepFun `step3` maps to `step-3` in the receipt only.
- Native Decision API: Alibaba Cloud Model Studio has an official System One decision surface for classification, yes/no, score, distributions and confidence with text/image inputs. The docs name Alibaba as inference service provider, not underlying model author, so no Alibaba creator attribution or model YAML is made. Upstage Solar Decide and Solar Decide Flash are creator-developed native System One models; beta agreement and prices are recorded.

## Source coverage and remaining gaps

- **Baidu and StepFun bounded source pass (2026-12-17):** all 17 Baidu and 62 StepFun receipt identities were re-reviewed against accessible first-party model, pricing, product and lifecycle sources; each now has a nonempty item-specific rationale and source/fetch outcome in the TSV. This does not mean every legacy field is independently refreshed.
- Baidu receipt dispositions: 3 existing refreshed, 6 existing retained, 4 prior ownership-verified candidates held, 1 exact API-ID candidate has a final verified-ID/held-for-current-route-and-metadata-gaps disposition, 2 prior exclusions, and 1 noncanonical ID excluded. StepFun: 7 existing refreshed, 10 existing retained, 11 current exact-ID candidates have final verified-ID/held-for-route-spec-lifecycle-gaps dispositions, 14 prior ownership-verified candidates held, 17 blocked candidates, 1 family/noncanonical mapping held, and 2 image candidates excluded based on official retirement/unavailability evidence. No new Baidu or StepFun YAML was promoted in this pass.
- Baidu's official model list, updated 2026-12-03, exposes ERNIE 5.5 Flash Preview and ERNIE-Light-DT-1.0 in the ERNIE text/deep-thinking endpoint tables, with respectively 1M/1M/1M and 1M/1M/128K context/input/output limits. The official Quick Start gives the exact `ernie-4.0-turbo-8k` API model sample; the official billing page also names that model. It is held from YAML because current route, limits, modalities and model-specific price were not established. Bare `ernie-light-dt` is excluded as a noncanonical alias/label; the canonical existing ID is `ernie-light-dt-1.0`.
- Baidu official pricing page (updated 2026-12-14) confirms ERNIE 5.1 CNY per 1K-token prices by prompt length: <=32k input/output 0.004/0.018; >32k and <=128k 0.006/0.022. Existing YAML USD amounts were removed and typed offers preserve the CNY tiers. The current Qianfan product page lists ERNIE-Light-DT at CNY 8/0.8/28 and ERNIE 5.5 Flash Preview peak-hour 08:00-22:00 input/cached/output at CNY 1/0.1/4 per million tokens. The page does not specify the timezone. Existing 5.5 Flash USD summary remains flagged as unconfirmed because the international pricing URL `https://intl.cloud.baidu.com/en/doc/qianfan/s/Jm8r1826a-intl-en` could not be retrieved. Its CNY offer is separately captured; no currency conversion was performed.
- Other existing Baidu IDs absent from the current ERNIE table remain unchanged. This absence is not treated as a retirement signal. Existing lifecycle values are retained with the exact gap recorded per row. The prior R01 ownership-reviewed image/21B candidates remain held because the current endpoint catalog does not verify their active API route, current limits, billing or lifecycle. `ernie-5.5-flash-base` remains excluded as a packaging/base variant; `ernie-image-aes` remains excluded under the prior derivative/third-party finding.
- Upstage official history/pricing/docs support the 11 refreshes and the four added records. Older dated API model candidates remain held as historical versions or blocked pending exact metadata and catalog compatibility review.
- Alibaba official model, speech, text, image, embedding and rerank docs verify the listed candidate IDs, but several are held because full canonical limits/pricing/region/lifecycle fields are not reconciled. `qwen-mt` and `qwen-ocr` are family labels; `z-image` lacks explicit mapping to API ID `z-image-turbo`.
- Tencent official docs independently verify `hunyuan-a13b`, `hunyuan-functioncall`, `hunyuan-translation-lite`, `hunyuan-turbos-vision-video`, and `hunyuan-vision` as model/API identifiers. Several legacy API pages are marked pre-shutdown, so candidates remain held for lifecycle and current route review. Function/tool calling is generic model behavior, not a native Decision API. `hunyuan.tencentcloudapi.com` is an API hostname artifact; bare `hunyuan-turbos` is not the current canonical `hunyuan-turbos-latest` ID.
- StepFun official pricing detail was accessible and current; it confirms exact API IDs and commercial terms for Step 5, Step 5 Preview, Step 3.7 Flash, Step 3.5 Flash, Step 3.5 Flash 2603, Step 1o Turbo Vision, StepAudio 2.5 and StepAudio 3 variants. StepAudio 3 pricing became effective 2026-11-23 at 12:00 UTC+8. Existing YAMLs now record cache-miss/cache-hit/output distinctions, exact audio-minute/hour/character units, rounding, and effective date where the source specifies them. Step 3.7 Flash pricing was corrected to USD 0.20/1M cache-miss input, 0.04 cached input, 1.15 output; Step 3.5 Flash to 0.10/0.02/0.30. StepAudio 2.5 ASR now uses USD 0.05 per audio hour rather than a rounded per-minute approximation.
- The realtime cookbook example uses `stepaudio-3-realtime-preview`, while the pricing page lists `stepaudio-3-realtime`; the receipt records this ID distinction and no alias/equivalence is inferred. StepAudio 2 and StepAudio 2 Mini official guides confirm the first-party audio family and capabilities, but no current model-specific price was found; prior $0 input/output claims were changed to unknown. Their legacy 32,768 context and one-token output values were preserved because current first-party material did not establish replacement limits; the TSV records that field-level gap.
- StepFun StepAudio guide identifies model families, including exact `step-1o-audio`; official StepAudio pricing docs identify exact current ASR, TTS, realtime, music and generation API IDs. These candidate rows remain held if endpoint-specific limits/route/lifecycle were not established. Historical HF first-party authorship candidates remain ownership leads and were not treated as current API availability. The exact Step 5 Preview model's text/image/video input and text output is documented in its official cookbook; those fields were not copied to separate `step-5`.
- StepFun official image retirement notice explicitly retires `step-2x-large` and the existing `step-image-edit-2` on 2026-10-10 and says the image APIs stopped serving. `step-1x-edit` is stated already unavailable. The existing `step-image-edit-2` YAML now records retired/sunset 2026-10-10 and has no invented current price.
- **StepFun fetch failure vs source evidence:** the exact English and Chinese Markdown model-list pages could not be fetched through the documentation reader (`https://platform.stepfun.ai/docs/en/guides/models/list.md`; `https://platform.stepfun.com/docs/zh/guides/models/list.md`). The linked detailed StepAudio 3 model pages also returned reader internal errors: `https://platform.stepfun.com/docs/zh/guides/models/stepaudio-3-realtime.md`, `.../stepaudio-3-tts.md`, `.../stepaudio-3-gen.md`, `.../stepaudio-3-music.md`, `.../stepaudio-3-asr.md`. This is a reader/source-access failure, not an official 403/429 or provider endpoint failure. Accessible official pricing/audio/homepage sources independently verify the IDs explicitly cited above; every other record has a concrete missing-field or exact-ID gap in the TSV. Neither fetch failure nor omission is used to infer retirement.
- The earlier W42-R08 crawl separately recorded transient Baidu and StepFun fetch failures, making that staged run publication-ineligible. The currently accessible Baidu pages and StepFun pricing/audio/homepage/retirement pages are independent public-document evidence; no live provider API request or paid call was made during this bounded pass. Baidu's inaccessible international price page and StepFun's inaccessible model-list Markdown remain separate current-reader access gaps.
- Native Decision API: neither Baidu nor StepFun documentation reviewed here identifies a typed, native decision/judgment primitive distinct from structured output or tool/function calling. The reviewed Baidu docs separately label structured output and function calling; Step 5 cookbook shows a conventional application-executed tool-call loop. No Decision API capability is assigned.
- Remaining provider-candidate claims without exact first-party confirmation are marked blocked. This is a partial lane outcome, not a full-provider refresh.

### Legacy default-like limits requiring source work

Current Lane B YAML scan found `context_window: 4096` on 9 records and `max_output_tokens: 1` on 33. The latter are image/audio/video/3D outputs in most cases, but no blanket assumption was made. Two Upstage Embedding 1 values (4096) have current official lifecycle docs but the exact context limit was not independently sourced here. Six older Moonshot text models also carry 4096 with June evidence. The `max_output_tokens: 1` set includes Alibaba image/video, ByteDance image/video/3D, MiniMax image/video/audio, StepFun audio/image, Xiaomi TTS; exact generation count vs token semantics need per-record evidence. Values were preserved where evidence was unavailable; only source-backed facts were changed.

## Legacy default-like limits requiring source work

Current Lane B YAML scan found `context_window: 4096` on 9 records: `qwen3-tts`; Moonshot `kimi-k2-0711-preview`, `kimi-k2-0905-preview`, `kimi-k2-thinking-turbo`, `kimi-k2-thinking`, `kimi-k2-turbo-preview`, `kimi-thinking-preview`; Upstage `solar-embedding-1-large-passage`, `solar-embedding-1-large-query`. Six older Moonshot text models cite June 2026 docs; the two Upstage Embedding 1 records have current official lifecycle sources but this lane did not independently verify their numeric context capacity. Alibaba Qwen3 TTS cites May/June 2026 docs; its 4096 limit needs fresh confirmation.

The scan found `max_output_tokens: 1` on 33 records: Alibaba `qwen-image-2.0-pro`, `qwen-image-edit-max`, `qwen-image-max`, `qwen3-tts`, `wan-2.1`, `wan-2.6`, `wan-2.7`, `wan2.7-image-pro`; ByteDance `seed3d-2.0`, `seedance-1.0`, `seedance-1.5-pro`, `seedance-2.0`, `seedream-4.0`, `seedream-4.5`, `seedream-5.0-lite`; MiniMax `hailuo-video-01`, `image-01`, `minimax-hailuo-02`, `minimax-hailuo-2.3`, `music-1.5`, `music-2.0`, `music-2.5`, `speech-02-hd`, `speech-02-turbo`, `speech-2.5`, `speech-2.6`, `speech-2.8`; StepFun `step-audio-2-mini`, `step-audio-2`, `step-image-edit-2`; Xiaomi `mimo-v2-tts`; and Upstage `solar-embedding-1-large-passage`, `solar-embedding-1-large-query`. For media generation, one output may be a generated item count rather than token limit; field semantics need per-record evidence. No values were altered based on the pattern alone.

## Provider receipt counts

The table counts exact receipt identities by baseline catalog/W42/W41 and their union; after the receipt consistency pass the union remains 782/782 unique identities. Current Lane B model YAML count is 264 (229 at baseline plus 35 evidence-backed additions).

| Provider | Existing | Latest | Prior | Union |
|---|---:|---:|---:|---:|
| alibaba | 50 | 72 | 60 | 128 |
| baidu | 9 | 7 | 6 | 17 |
| bytedance | 27 | 44 | 15 | 73 |
| iflytek | 3 | 9 | 14 | 17 |
| inclusionai | 3 | 22 | 23 | 26 |
| kakao | 3 | 29 | 29 | 32 |
| lgai | 2 | 17 | 15 | 19 |
| meituan | 3 | 22 | 22 | 25 |
| minimax | 27 | 20 | 19 | 53 |
| moonshot | 19 | 10 | 13 | 32 |
| naver | 7 | 6 | 0 | 13 |
| sensetime | 3 | 18 | 42 | 45 |
| stepfun | 17 | 42 | 21 | 62 |
| tencent | 13 | 21 | 16 | 36 |
| upstage | 17 | 60 | 17 | 79 |
| xiaomi | 10 | 15 | 20 | 32 |
| yi | 6 | 24 | 24 | 30 |
| zai | 17 | 37 | 46 | 63 |

Checks: receipt row/blank-field consistency was checked with a non-compiling local script. Builds, application execution, validators, tests, pricing scrapers and live provider API calls were NOT RUN per task/repository policy.

### Tencent + Xiaomi focused official-source pass (2026-12-17)

This bounded pass refreshed all 36 Tencent and 32 Xiaomi receipt identities (68 union rows total) against official current model, pricing, lifecycle and release pages. Existing records were changed only where a first-party source supported the field. Candidate identities absent from current API listings remain held with explicit route/spec gaps; absence is not treated as retirement. Candidate and existing model YAML are not copied from W42 staging.

**Tencent** — Current TokenHub model list and pricing pages were reviewed: `https://cloud.tencent.com/document/product/1823/130051` and `https://cloud.tencent.com/document/product/1823/130055`. The official June retirement notice is `https://cloud.tencent.com/announce/detail/2301`; migration guide is `https://cloud.tencent.com/document/product/1823/131382`.

- Refreshed Hy3 as the current `hy3` text API with documented 256K context, 192K maximum input and 128K maximum output. Recorded the official CNY-per-million-token rates separately for online and batch inference: online input 1/output 4/cache hit 0.25; batch input 0.5/output 2/cache hit 0.125. Hy3 exposes ordinary structured output and function calling; neither qualifies as native typed Decision API.
- Kept Hy3 Preview available because Tencent's migration guide explicitly says it is supported; the current list/pricing pages do not give it current limits/rates, so those remain explicitly historical/unknown rather than guessed. Marked Hy4 Preview retired on its directly listed 2026-12-07 delisting date; prior price table values are not claimed as current.
- Applied source-backed retirement to old Hunyuan text API records, and to Hunyuan Image 3.0 (`hy-image-v3`, delisted 2026-11-12). Confirmed HY-Video-1.5 API ID `hy-video-1.5` and text/image-to-video generation; public per-model price/limit details are not present in the reviewed pages, so those remain unknown.
- Added `models/tencent/hunyuan-turbos-vision-video-20250728.yaml` using the exact TokenHub API ID for a separate video-understanding model (video input, text output, 32K context / 24K input / 8K output; CNY 3/9 per million input/output tokens). The bare W42 family name is recorded as an alias proposal in the receipt only; `aliases.yaml` was not edited. It is not conflated with HY-Video-1.5 generation.
- Carried forward W41 Tencent embodied and parameter-sized Hy-MT research checkpoints as first-party candidates, while holding their separate model/API identity, current release lifecycle, metadata and public pricing because current TokenHub docs enumerate API families, not these checkpoint IDs. Marked the legacy function-call candidate retired and explicitly not a Decision API. No other native Decision API surface was found in the reviewed current TokenHub language-model docs.

**Xiaomi** — Current supported models, pricing, deprecation and release sources: `https://mimo.mi.com/docs/en-US/quick-start/model`, `https://mimo.mi.com/docs/pricing`, `https://mimo.mi.com/docs/updates/deprecate`, `https://mimo.mi.com/platform/docs/en-US/updates/model`.

- Marked the four MiMo V2 API records retired on 2026-06-30 with the provider-published replacements; marked V2.5 and V2.5-Pro retired on 2026-10-21 10:00 UTC+8 with V2.6 Flash/Pro replacements.
- Refreshed V2.6 Pro, Flash and Pro Ultraspeed with source-published full-modal text/image/video/audio input, text output, 1M context, 128K output and ordinary function/structured-output features. Recorded real-time CNY and USD pricing with cache-hit, cache-miss and output components kept distinct. Recorded batch tariffs only for Pro and Flash; Ultraspeed is explicitly not batch-priced. Xiaomi's function-call/structured-output features are not a typed native Decision API; none found.
- Refreshed existing TTS source and limited-time-free status, retaining exact numeric limit fields as unknown because the docs publish only nominal “8K” limits without a precise integer convention. Added `models/xiaomi/mimo-v2.5-asr.yaml` from the exact official current API ID and June 2 release. Recorded CNY 0.5/USD 0.074 per input-audio hour; the docs state durations are measured to the second then converted to hours. Its nominal 8K/2K limits are retained as unknown for the same integer-precision reason.
- Recorded the two official TTS voice-clone/voice-design IDs as supported API modes, not independent model families. Kept prior first-party MiMo checkpoint candidates held where the current platform model page gives no exact route/spec/pricing. W42-only exact IDs absent from that page have item-level “not listed; no retirement inferred” dispositions.

Receipt dispositions cover every Tencent and Xiaomi row individually; see the TSV's `w43_verification`, `disposition`, `rationale`, `catalog_source_urls`, `reviewed_fields` and alias-proposal columns. No aliases/global files were edited. `git diff --check` is the only requested check performed for this pass. Tests, builds, validator, app execution, live provider API calls, deployment, push and PR actions were NOT RUN.

## ByteDance and Z.AI (2026-12-17)

- Reviewed all 73 ByteDance and 63 Z.AI identities in the Lane B receipt against current first-party model/API and pricing pages. Each row has a final disposition, rationale, reviewed-field list, source URLs, and verification date. The larger lane receipt remains 782 exact identities total.
- ByteDance sources: ModelArk model list `https://docs.volcengine.com/docs/ark/model-list?lang=en`, pricing `https://docs.volcengine.com/docs/ark/model-pricing?lang=en&redirect=1`, lifecycle/release notices, and official Seedream, Seedance, embedding, and video-generation guides. Z.AI sources: current overview/pricing/API pages at `https://docs.z.ai/guides/overview/overview.md`, `https://docs.z.ai/guides/overview/pricing.md`, `https://docs.z.ai/api-reference/llm/chat-completion.md`, plus linked official model guides and publisher-owned `zai-org` model cards.
- Refreshed 17 existing ByteDance records with current source provenance and updated sourced limits, modalities, or price semantics where available. Ten exact legacy routes remain unchanged beyond source provenance because the reviewed current model matrix did not establish their current route, price, or lifecycle; absence is not treated as retirement. Added eight first-party current Ark API records: Seed Evolving, Seed Character, Seed 2.1 Pro/Lite, Seedance 2.0 Fast/Mini and 2.5 Flash, and Embedding Vision. Preserved online vs batch pricing, prompt tiers, cache meters/storage, image/video units, and multimodal meters as separate offers or explicit non-scalar pricing notes.
- Refreshed 15 existing Z.AI models from the current model/pricing matrix and retained two legacy records with exact-route gaps. Added 12 current API records covering FlashX/Legal, X/AirX variants, vision, image/video generation, ASR, and GLM-4-32B. The receipt separately holds 21 first-party open-weight checkpoints where no distinct current hosted API ID/tariff was established, and excludes 12 prior duplicate/variant/derivative/artifact findings without deleting old catalog rows.
- Exact API-ID alias proposals are recorded in the receipt only; `aliases.yaml` is unchanged. Image/video and audio tariffs remain per image, video, or audio token/minute as documented; they are not normalized to token rates. ByteDance Seedance prices that vary with input-video presence and output resolution are retained as separate rate offers, with actual usage-derived cost called out.
- Neither ByteDance Ark nor Z.AI docs reviewed here provide a distinct native typed Decision API primitive. Their structured output, tool/function calling, and agent features are not assigned Decision API capability.
- Lane B contract repair: added `max_output_tokens_state: unknown` for iFlytek Spark X2.6 4B's null output limit; removed duplicate output-state keys from Kakao Kanana 2 V Decide 3B and LG AI EXAONE 4.5 33B; and corrected Tencent Hy4's output state to `known` while removing the unsupported `release_date_state` property. Hy4's `replacement: hy4` on the retired preview record matches the new exact catalog ID and the schema's canonical-ID pattern (`^[a-z0-9][a-z0-9._-]*$`), so it is retained. Z.AI GLM-5.3 had numeric context/output values paired with `unknown` states; both values are now null to satisfy the schema's state/value conditionals without promoting undocumented limits. Moonshot cache-write was verified as a separate source-priced dimension and retained as documented; Upstage directions were subsequently resolved from first-party cached-input descriptions. No source facts were inferred to satisfy pricing heuristics.
- Follow-up Lane B pricing contract repair: Kimi K3, K3.1 Pro, and K3.1 Pro Highspeed cache-write components now use the `cache_write_tokens` meter while preserving their separately priced `cached_read` hits and documented rates. Upstage Solar Mini 4, Solar Mini 4.5, Solar Decide, Solar Decide Flash, and Solar Pro 4 cached-input components are classified as `cached_read` per the official `Input(Cached)` / cached-price descriptions. Z.AI GLM-4.5 Flash, GLM-4.6V Flash, and GLM-4.7 Flash had ambiguous “free for limited time or free” pricing; model and component pricing are now `unknown`, with no invented zero scalar or unconditional free offer. No other Z.AI model YAML in this lane has `pricing_state: free`.
- No live provider API or paid call was made. No tests, validator, builds, or application execution were run; only the required non-compiling diff whitespace check was used for this slice.

## iFlytek, Kakao, LG AI Research, and Meituan (2026-12-17)

This focused pass reviewed all 93 exact receipt identities in these providers (iFlytek 17, Kakao 32, LG AI Research 19, Meituan 25). Every identity has a final item disposition, rationale, source URL(s), verification state, and reviewed-field/gap notes in `w43-lane-b-reconciliation.tsv`. Existing records were retained unless the cited first-party source justified a field refresh; no staged W42 YAML was copied and no shared alias file was edited.

- **iFlytek:** refreshed three existing Spark records against the official legacy HTTP/API specification, including documented context/output limits and Spark 4.0 Ultra function calling. Added `spark-x2.6-4b` from the current MaaS model matrix and Chat/Responses allowlist. The official retirement notice says Spark X2.5 4B and 1.7B were taken offline 2026-12-16; those exact API candidates are excluded from promotion as retired, with X2.6 replacement evidence recorded. X2.6 1.7B appears in the gallery but is absent from the current Chat/Responses allowlist, so it is held with the exact route gap. Legacy family labels and `-base` community namespace variants remain separate/held or excluded with per-row rationale. Gallery free status is recorded as a temporary free offer with no published end date, not a numeric zero price. Reviewed Chat/Responses use and ordinary function calling; no native typed Decision API was identified.
- **Kakao:** existing Kanana 1.5 records remain first-party open-weight checkpoints; absent per-checkpoint Kakao-hosted price/API/lifecycle and output-limit details are explicitly left unresolved. Added `kanana-2-v-decide-3b-2611` as an open-weight native decision model: Kakao's model card and research post document Noul/Choice/Score probabilistic primitives, text/JSON and optional image input, 20,480-token input context, up to 10 images, and self-hosted `POST /v1/systemone`. This is the sole genuine native typed Decision API found in this four-provider slice. Kakao's Kanana-2 README states the mid-2601 checkpoint is identical to base-2601; the duplicate candidate is excluded without deleting a catalog record.
- **LG AI Research:** retained two existing EXAONE records and added `exaone-4.5-33b` using the official LGAI card and release post: open-weight text/image-to-text VLM with 262,144-token context. Its local OpenAI-compatible serving does not establish an LG-hosted API price or output cap. Candidate EXAONE and K-EXAONE checkpoints are dispositioned individually; Path repositories have an explicit public-reader agreement gate, and other cards lack exact hosted route/tariff/lifecycle/limit evidence. No native typed Decision API was identified.
- **Meituan:** retained three existing Flash checkpoints without inferring retirement from their omission from current API docs. Added `longcat-2.0` and `longcat-2.5`. Official sources publish LongCat-2.0's 1M context and distinct standard versus limited-time USD token/cache rates; the price page says pay-as-you-go supports 2.0 while the current Quick Start lists 2.5, so the documentation discrepancy is called out rather than used to infer shutdown. Current 2.5 docs confirm exact API identity, 1,048,576 context, 262,144 output, and text/image input; its tariff was not found. The Audio Codec component is excluded as a supporting pipeline component, not an independent model/API. Remaining official LongCat checkpoints are held with exact route/spec/tariff gaps. No native typed Decision API was identified.

The item receipt and changed YAML sources identify the pages checked and verification date (2026-12-17). Current public pages do not provide authoritative full hosted pricing/lifecycle/output metadata for many open-weight checkpoints; those fields remain unknown. No paid call, live provider API request, test, validator, build, or application execution was performed. The only check for this slice is the requested non-compiling `git diff --check`.

## NAVER, InclusionAI, and 01.AI Yi (2026-12-17)

This pass reconciled all 69 receipt identities: NAVER 13, InclusionAI 26, and Yi 30. Each row now has a dated source, final disposition, and concrete field gap or evidence rationale. No YAML was added because the new candidates did not have sufficiently complete current API/price/lifecycle metadata. Existing records received first-party source refresh; sourced field corrections are limited to the facts listed below.

- **NAVER:** Reviewed CLOVA Studio model and limits reference (`https://guide.ncloud-docs.com/docs/en/clovastudio-info`), the official HyperCLOVA product page (`https://clova.ai/en/hyperclova`), CLOVA Studio product/pricing access (`https://clova.ai/en/clova-studio`), and the official SEED technical posts. Seven existing records were source-refreshed. CLOVA Studio docs list HCX-005/007 and DASH-001/002, current chat-completions access for HCX-005/007/DASH-002, exact combined/input/output limits, and image understanding for HCX-005. They say fees depend on usage/token count and rates are managed in the authenticated NAVER Cloud console; no public per-model tariff was available. DASH-001 limits were documented, but the current API list does not establish a current route; status is retained without retirement inference. SEED 8B Omni and SEED Think 32B remain creator-developed open-weight checkpoints; corrected their inferred USD hosted prices to unknown because no matching NAVER hosted tariff or exact API ID is published. Six additional SEED repository candidates are held: creator family/model identity is supported, but exact public hosted route, per-model tariff, and complete limits/lifecycle are not established. No native typed Decision API was found; reasoning/thinking and generic model outputs do not meet that definition.
- **InclusionAI:** Refreshed the three existing creator checkpoints against their first-party Hugging Face model namespace/collection and transparency index (`https://huggingface.co/inclusionAI/collections`, `https://huggingface.co/inclusionAI/AI-Transparency`). Twenty-two exact checkpoint candidates are verified as first-party open-weight model identities but held from YAML because the reviewed sources do not establish a first-party hosted API ID, per-model tariff, complete route limits, or lifecycle. The `Ling-3.1-flash-base` packaging/runtime variant exclusion is retained from prior audit with no catalog deletion implied. Candidate family cards cover text, vision, audio, TTS, image-generation, and reasoning checkpoints; no official hosted-service route/price can be inferred from Hugging Face availability. Ring reasoning is not a typed native Decision API; none was found.
- **Yi:** 01.AI's API documentation (`https://platform.01.ai/docs`) currently lists `yi-large`, `yi-large-turbo`, `yi-large-fc`, and `yi-vision`, documents the `POST /v1/chat/completions` route, and publishes per-1M-token USD rates and context sizes. Corrected existing `yi-large` and `yi-vision` to active/current API records with official limits/pricing (Yi Vision output cap remains unknown). The public current docs list `yi-large` at 32K and USD 3/3 per million input/output tokens, and `yi-vision` at 16K and USD 0.19/0.19. Their current listing conflicts with a prior blanket 2026-09-03 shutdown assertion. For four other existing legacy API names absent from the current model table, retained existing lifecycle values and recorded that no exact item-specific retirement notice was found; omission alone does not prove shutdown. Twenty-four first-party Yi/Yi-1.5/Yi-Coder/Yi-VL open-weight checkpoint identities are individually held from hosted API promotion, including base/chat/context-size variants; prior variant flags are not treated as creator-ownership exclusions. No native typed Decision API exists in the reviewed API docs; function calling (`yi-large-fc`) is generic tool execution.

Receipt rows explicitly separate creator identity, hosted API ID/access, modality/limits, price units, and lifecycle. `aliases.yaml` is untouched. No live API or paid call, test, validator, build, or application execution was performed. `git diff --check` is the only check run for this slice.

## MiniMax, Moonshot, and SenseTime (2026-12-17)

This final Lane B provider slice reconciled all 130 exact receipt identities: MiniMax 53, Moonshot 32, and SenseTime 45. Every row now has an item-specific disposition, rationale, source URL(s), verification, and reviewed fields/gaps. The original W42 review queue contained only `unsupported`, `unverified`, and `new_model` entries for these three providers; its lack of pricing rows was not treated as pricing evidence. The later hosted R07 repair independently found and resolved 35 billing-contract errors in other Lane B providers; see the residual receipt.

- **MiniMax:** Reviewed official model overview `https://platform.minimax.cn/docs/guides/models-intro`, text model matrix `https://platform.minimax.cn/docs/guides/text-models-matrix`, H3 V2 video API `https://platform.minimax.cn/docs/api-reference/video-generation-v2-create`, and T2A docs `https://platform.minimaxi.com/document/T2A%20V2?key=66719005a427f0c8a5701643`. Refreshed three current text records (M3, M4, M3.1 Flash) from the matrix for API family, 1M context, modality and output ceiling. Refreshed three H3 records for exact video API family and generation input modalities; the API uses account purchase/checkout and no public per-resolution/per-second API rate was confirmed. Refreshed five current/historic TTS records and recorded exact source IDs where documented; public current per-character rates/output caps remain unverified. M3/M4 text scalar pricing stays unknown where no public API tariff was found. Candidate H3 image/video/H3 Max and M4 Highspeed identities are held when a complete current unit price/spec/API record was not public; extraction artifacts and known packaging variants stay excluded. MiniMax Plan/Music notes were not misread as per-call model API prices. No native typed Decision API found.
- **Moonshot:** Reviewed current first-party model list `https://platform.kimi.ai/docs/models`, pricing explanation `https://platform.kimi.ai/docs/pricing/chat`, quickstart `https://platform.kimi.ai/docs/get-your-api-key`, and official platform rate cards `https://platform.kimi.ai/`. Updated explicit deprecated status for model IDs listed as deprecated. K2.6 and K2.7 Code/Highspeed are marked deprecating/restricted for newly registered users from 2026-10-31 with planned end-December retirement; no shutdown/sunset date was invented. Updated K3 and K3.1 Pro to the documented current 1M context and separate USD/MTok input, output, cache-write and cache-hit offers; added `models/moonshot/kimi-k3.1-pro-highspeed.yaml` from the official API ID, 1M context, native vision, compatible API access and price source. K3.1 output cap remains unknown. Ten first-party open-weight/audio/vision candidates are held without a distinct current hosted route; known checkpoint variants/derivatives remain exclusions. Tool calls and the platform's random-choice tool are not native typed Decision API models. No native typed Decision API found.
- **SenseTime:** Reviewed TokenPlan current docs/API base `https://token.sensetime.com/docs`, exact roster `https://token.sensetime.com/docs/guides/account/model-list`, SenseTime FAQ `https://www.sensetime.com/en/faq`, and legacy product price table `https://platform.sensenova.hk/product/APIService/pricing/`. Refreshed three existing YAML source sets. Current TokenPlan docs expose a mixed-creator hosted roster (including DeepSeek/GLM/Qwen and ByteDance ASR/TTS), so these hosted third-party services were not attributed to SenseTime as model creator. The existing V6 Pro/Turbo and Loop model records are not listed in current TokenPlan; SenseTime FAQ warns omission is not a formal shutdown/replacement, so status and fields were retained without retirement inference. Legacy V6 price rows are not presented as current TokenPlan prices. First-party U1/MARS/SI checkpoint candidates are held when the current TokenPlan exact API ID, billing unit, and full limits are unavailable; upstream InternVL/Qwen/BAGEL derivatives remain excluded by verified creator lineage. No native typed Decision API found.

The cross-provider Decision API check found no native typed primitives in MiniMax, Moonshot, or SenseTime; generic reasoning, structured output, agent workflows, and tool/function calling remain excluded. `aliases.yaml` is unchanged. No live or paid provider API call, test, validator, build, or application execution was performed. Only the non-compiling `git diff --check` was run.

## Wave 4.3 consolidated contract repair slice (2026-12-18)

This repair slice covers 55 existing model YAMLs in BFL (1), ByteDance (5), HeyGen (11), Luma (2), Meshy (3), Pika (4), Recraft (3), Xiaomi (3), and Z.AI (23). The updates remove unsupported legacy pricing keys and offer qualifier keys, preserve their original source-specific meaning in supported qualifier notes or `docs/audits/w43-lane-b-pricing-notes.md`, and correct catalog states only where reviewed evidence supported the values. Conditional or promotional/free components are not represented as unconditional model-level free pricing. Exact source/rate/term gaps remain explicit in model unpriced reasons or the companion pricing notes; no currency conversion was performed.

Scope includes the reported pricing-contract error providers HeyGen, BFL, ByteDance, Recraft, Xiaomi, and Z.AI, plus Meshy, Luma and Pika affected by the same conditional/unsupported qualifier contracts. This is a repair receipt, not a claim that all provider metadata or catalog lifecycle gaps were independently refreshed. `aliases.yaml`, shared integrated manifest, and global pricing reconciliation remain owned by the integration lane. No new model IDs were promoted in this slice. No application build, validator, test, scraper, or paid API call was run.

## Lane B lifecycle and conditional pricing follow-up (2026-12-18)

- **Xiaomi MiMo V2.5 TTS:** `models/xiaomi/mimo-v2.5-tts.yaml` records `pricing_state: unknown` and `pricing: null` because the model-level contract cannot represent a time-limited free promotion with no stated end date. The typed offer remains `free` with its conditional qualifier and official pricing source: https://mimo.mi.com/docs/pricing. This preserves the observed offer without claiming permanent free pricing.
- **Moonshot:** The first-party model list https://platform.kimi.ai/docs/models confirms deprecated/restricted status for `kimi-k2-0711-preview`, `kimi-k2-0905-preview`, `kimi-k2-turbo-preview`, `kimi-k2-thinking`, `kimi-k2-thinking-turbo`, `kimi-thinking-preview`, `kimi-k2.6`, `kimi-k2.7-code`, `kimi-k2.7-code-highspeed`, `moonshot-v1-8k`, `moonshot-v1-32k`, `moonshot-v1-128k`, and the 8k/32k/128k vision-preview variants. It does not name direct successors for these exact IDs. Existing explicit mappings for `kimi-k2` to `kimi-k2.6` and `kimi-k2.5` to `kimi-k3` remain. The exact retired/deprecated IDs with no listed successor now carry the evidence-scoped `no_documented_successor` record; no replacement is inferred from newer model listings.
- **Tencent Hunyuan:** Official item documentation/retirement references confirm lifecycle status for `hunyuan-a13b-instruct` (https://cloud.tencent.com/document/product/1823/131382), `hunyuan-image-3.0` (https://cloud.tencent.com/document/product/1823/135600), and `hunyuan-lite`, `hunyuan-pro`, and `hunyuan-translation` (https://cloud.tencent.com/announce/detail/2301; https://cloud.tencent.com/document/product/1823/131925). For the three R09-affected IDs, reviewed sources name no canonical successor; those records use the evidence-scoped `no_documented_successor` reason. The other legacy records remain unchanged unless their own YAML cites a supported mapping.

No provider/model counts or dispositions changed in this follow-up.

## Lane B OfferKey consolidation follow-up (2026-12-18)

Consolidated conflicting duplicate Rust OfferKey groups in 49 Lane B model files, including `models/bytedance/doubao-seed-evolving.yaml`. Source-backed component rates, meters, directions, units, denominations, source URLs, verification dates, and exact prices were preserved. Offer-level tier and region distinctions remain in supported component qualifiers. The integrated pricing contract stores billing mode at the offer level and includes it plus effective date boundaries in `OfferKey`; distinct sync/batch and temporal offers remain separate. Deserialization promotes a legacy component billing-mode qualifier only when all specified modes agree, and rejects conflicts. See the [R07–R09 residual receipt](w43-residual-contract-repair.tsv) and [R10–R11 hotfix receipt](w43-r10-r11-repair.md).

## Final residual contract repair (2026-12-18)

The hosted Validate residual pass corrected 35 Lane B billing errors (ByteDance 13, Z.AI 19, Xiaomi 2, StepFun 1), 11 Xiaomi official-provenance errors, and 18 lifecycle/replacement errors (Moonshot 15, Tencent 3). Exact hosted messages, sources, and dispositions are itemized in [the R07–R09 residual receipt](w43-residual-contract-repair.tsv); pricing queue outcomes remain in the [97-row pricing reconciliation](w43-pricing-resolution.tsv). Conditional regional, sync/batch, cache, prompt-tier, and temporal rates remain distinct. No date or successor was inferred.

# Wave 3 Decision API Contract & `almanac-web` Compatibility Guide

> Status: Wave 3 shared contract baseline (`codex/wave3-integrated`).
> Related issues: [#101](https://github.com/wihlarkop/almanac/issues/101), [BE-17 #72](https://github.com/wihlarkop/almanac/issues/72), [BE-10 #64](https://github.com/wihlarkop/almanac/issues/64).

## 1. Design Principles

1. **Separate model identity from API endpoint family and capability.** A dual-use model that exposes both generative endpoints (e.g. `/v1/responses`) and native decision endpoints (e.g. `/v1/decisions`) remains **one** canonical `models/<provider>/<id>.yaml` entry.
2. **Never conflate prompted JSON with native Decision APIs.** `decision_api.native: true` and `endpoint_family: decisions` (or `supported_endpoint_families: [..., decisions]`) are reserved exclusively for first-party native discriminative / System One endpoints or open-weight native decision models. Generic LLMs using `response_format: json_schema` or tool-calling remain generative (`decision_api` omitted or `native: false`).
3. **Isolate endpoint-specific pricing, context limits, and availability.** Never copy text-generation pricing, `max_output_tokens`, or context limits onto a decision endpoint without primary-source evidence. Native decision endpoints bill input-only or per-decision meters via scoped `pricing_offers` (`modality: decision`, `route: "POST /v1/decisions"` or `"POST /v1/systemone"`), while legacy `pricing` continues representing primary generative token rates when applicable.
4. **Distinguish hosted API availability from open-weight availability.** Use `decision_api.availability` (`hosted_api`, `open_weight`, `hosted_and_open_weight`, `preview`, `deprecated`, `retired`, `unavailable`, `unknown`).

## 2. Backward-Compatible Schema & REST API Changes

### 2.1 `schema/model.schema.json`
- `modalities.output`: adds `"decision"` alongside `"text"`, `"image"`, `"audio"`, `"video"`, `"embedding"`, `"music"`, `"3d"`.
- `endpoint_family`: adds `"decisions"` to the existing enum.
- `supported_endpoint_families` (optional, nullable array of `endpoint_family`): lists all native endpoint families supported by a single canonical model (e.g. `["responses", "chat_completions", "decisions"]`).
- `decision_api` (optional, nullable object, `additionalProperties: false`):
  - `native` (`boolean`, required when present)
  - `native_name` (`string | null`, e.g. `"System One"`, `"Decisions API"`, `"Gemini Decisions API"`, `"Perplexity Decisions"`)
  - `endpoints` (`string[]`, e.g. `["POST /v1/systemone"]`, `["POST /v1/decisions"]`)
  - `availability` (`hosted_api | open_weight | hosted_and_open_weight | preview | deprecated | retired | unavailable | unknown | null`)
  - `primitives` (`noul | predicate | boolean | choice | score | box | locate | span | number | rubric | probability | confidence`)
  - `supported_input_modalities` (`(text | json | image | audio | video | file)[] | null`)
  - `max_questions_per_request` (`integer >= 1 | null`)
  - `context_window` (`integer >= 1 | null`, decision-endpoint-specific limit)
  - `probabilities_supported` (`boolean | null`)
  - `confidence_semantics` (`string | null`)
  - `base_model_lineage` (`string | null`, e.g. post-training base model attribution per Section 1A)
  - `notes` (`string | null`)
  - `sources` (`{ url, last_verified? }[] | null`)

### 2.2 REST API & OpenAPI (`/api/v1`)
- `GET /api/v1/models` and `GET /api/v1/search`:
  - `endpoint_family=decisions` matches models whose primary `endpoint_family` OR `supported_endpoint_families` contains `decisions`.
  - `decision=true|false` filters strictly on `Model::supports_native_decisions()`.
  - `capability=decisions` remains supported via `capabilities.decisions: true`.
- `GET /api/v1/stats`:
  - `CatalogStats` adds `decision_models: usize` while preserving `models_by_endpoint_family` sum == `total_models`.
- `GET /api/v1/compare`:
  - Existing comparability guardrails prevent mixing decision-endpoint input-only rates or non-token meters with chat-completion input+output token rankings (`comparability_note` populated, `comparable_cost: null`).
- OpenAPI 3.1.0 (`utoipa`): all new optional fields serialize with `skip_serializing_if = "Option::is_none"` and `#[schema(nullable = false)]` to match existing client expectations.

## 3. Compatibility Requirements for `almanac-web` (Separate Repo — Do Not Modify Here)

1. **TypeScript DTO updates:**
   - Extend `EndpointFamily` union with `'decisions'`.
   - Add optional `supported_endpoint_families?: EndpointFamily[]`, `decision_api?: DecisionApi`, and `replacement_absence?: { reason_code: 'provider_discontinued' | 'no_direct_successor' | 'no_documented_successor'; summary: string; effective_date?: string; sources: { url: string; last_verified?: string }[] }` on `Model` (omitted when absent; never treat missing optional fields as `null` in strict client code). `no_direct_successor` is an explicit lifecycle mapping; `no_documented_successor` records that reviewed first-party evidence names no canonical replacement.
   - Add `decision_models?: number` on `CatalogStats`.
2. **Filtering & Discovery UI:**
   - Support `?decision=true` and `?endpoint_family=decisions` filters in catalog browse/search controls, distinct from JSON-mode/structured-output chat filters.
   - Surface native category labels (`System One`, `Decisions API`, `Perplexity Decisions`, etc.) and `hosted_api` vs `open_weight` badges.
3. **Model Detail & Endpoint-Specific Pricing:**
   - Render `decision_api` block (endpoints, primitives, `max_questions_per_request`, decision `context_window`, `probabilities_supported`, `confidence_semantics`, `base_model_lineage`).
   - Display `pricing_offers` grouped by `route` / `operation` / `billing_mode` / effective date window / modality so dual-use models (e.g. `openai/gpt-6-luna`) clearly separate `/v1/decisions` (`$0.10/1M` input, `$0` output) from `/v1/responses` (`$0.10/1M` input, `$0.50/1M` output).
   - Respect `CompareSummary.comparability_note` and never rank decision input-only tariffs against generative input+output token tariffs.
4. **Deployment order:** Deploy the updated backend before merging `almanac-web` UI changes consuming `?decision=true`, `decision_api`, `supported_endpoint_families`, or `decision_models`.

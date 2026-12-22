# API Contracts

This document summarizes the public REST contract. `/openapi.json` is generated from the registered Axum routes and is the detailed machine-readable reference.

Interactive API reference is available at `/swagger-ui/` and `/scalar` when the server is running. For copy and paste client examples, see [API consumer guide](api-consumers.md).

This API serves catalog metadata. It does not run inference or prove that a model is currently available from its creator.

---

## Base URL

```
http://localhost:8080/api/v1
```

---

## Response Envelope

JSON success and error responses use this envelope. A conditional `304 Not Modified` has no response body.

```json
{
  "success": true,
  "message": "OK",
  "data": { ... },
  "meta": {
    "request_id": "req-1a2b3c-1",
    "execution_time_seconds": 0.0012,
    "timestamp": "2026-05-07T10:00:00Z"
  },
  "error": null
}
```

| Field | Type | Description |
|---|---|---|
| `success` | `boolean` | `true` on success, `false` on error |
| `message` | `string` | `"OK"` on success; human-readable error message on failure |
| `data` | `object \| array \| null` | Payload on success; `null` on error |
| `meta` | `object` | Request metadata (see below) |
| `error` | `object \| null` | Error details on failure; `null` on success |

### Meta object

| Field | Type | Always present | Description |
|---|---|---|---|
| `timestamp` | `string` | Yes | ISO 8601 UTC timestamp of the response |
| `request_id` | `string` | Success responses (including a 422 validation result) | Echoes a valid bounded `X-Request-Id`, or a server-generated value; error bodies omit it, use the response header |
| `execution_time_seconds` | `number` | When available | Wall-clock time from request receipt to response |
| `limit` | `integer` | Paginated endpoints only | Effective page size after defaults and caps |
| `offset` | `integer` | Paginated endpoints only | Number of items skipped, clamped to `total_data` |
| `total_data` | `integer` | Paginated endpoints only | Total matching items across all pages |

---

## Error Format

```json
{
  "success": false,
  "message": "model not found",
  "data": null,
  "meta": {
    "timestamp": "2026-05-07T10:00:00Z"
  },
  "error": {
    "code": "MODEL_NOT_FOUND",
    "details": {
      "provider": "openai",
      "id": "gpt-99"
    }
  }
}
```

`error.details` is present for model, provider and alias not-found errors.

### Error codes

| HTTP status | Code | Description |
|---|---|---|
| 400 | `BAD_REQUEST` | Malformed or out-of-bounds query parameters or request body; `/validate` also uses this for unsupported media types |
| 404 | `NOT_FOUND` | Unknown route |
| 404 | `MODEL_NOT_FOUND` | No model matches the given provider and id |
| 404 | `PROVIDER_NOT_FOUND` | No provider matches the given id |
| 404 | `ALIAS_NOT_FOUND` | No alias matches the given key |
| 405 | `METHOD_NOT_ALLOWED` | Method is not supported for the route; `Allow` identifies supported methods |
| 408 | `REQUEST_TIMEOUT` | Request exceeded the 10-second server-side timeout |
| 413 | `PAYLOAD_TOO_LARGE` | Request body exceeds 64 KB |
| 429 | `RATE_LIMIT_EXCEEDED` | Per-IP request rate exceeded (when `RATE_LIMIT_RPS` is set) |
| 500 | `INTERNAL_SERVER_ERROR` | Unexpected server error |

### HTTP 422 is a validation result, not an error envelope

`POST /validate` separates a request that could not be processed from a request that was processed and failed the catalog check.

| Outcome | Status | `success` | `data` | `error` |
|---|---|---|---|---|
| Passed, possibly with warnings | 200 | `true` | `valid: true` | `null` |
| Processed, check failed | 422 | `true` | `valid: false` with `errors` | `null` |
| Malformed JSON, missing `model`, wrong media type | 400 | `false` | `null` | `BAD_REQUEST` |

There is no error code for the 422 case. Read `data.errors[].code`. Clients that throw on every non-2xx status must treat 422 as a normal response for this endpoint.

| Issue code | Reported in | Meaning |
|---|---|---|
| `MODEL_NOT_FOUND` | `errors` | No model id or alias matches; `suggestions` may list close matches |
| `AMBIGUOUS_MODEL_ID` | `errors` | The identity matches more than one record; `suggestions` lists `provider/model-id` choices |
| `PROVIDER_MISMATCH` | `errors` | The requested or qualified provider does not own the model |
| `MODEL_RETIRED` | `errors` | The model is retired; `suggestions` holds a documented replacement when one exists |
| `PARAMETER_REJECTED` | `errors` | The model is documented to reject the parameter |
| `MODALITY_UNSUPPORTED` | `errors` | The known modality list does not include the requested value |
| `MODEL_STATUS_UNKNOWN`, `MODEL_DEPRECATING`, `MODEL_DEPRECATED` | `warnings` | Lifecycle notice |
| `PARAMETER_DEPRECATED`, `PARAMETER_UNSUPPORTED` | `warnings` | Deprecated, or not listed as supported |
| `PARAMETER_SUPPORT_UNKNOWN`, `PARAMETER_SUPPORT_NOT_APPLICABLE` | `warnings` | Parameter support cannot be confirmed |
| `MODALITY_SUPPORT_UNKNOWN`, `MODALITY_SUPPORT_NOT_APPLICABLE` | `warnings` | Modality support cannot be confirmed |

`valid: true` means no error was found in catalog metadata. It is not a guarantee that a provider will accept the request.

---

## Pagination

List endpoints use zero-based offset pagination. `limit=0` selects the default and values above the maximum are capped. An offset past the end returns an empty array with the total matching count.

| Endpoint | Default `limit` | Maximum `limit` | `offset` |
|---|---|---|---|
| `/models` | 20 | 100 | yes |
| `/search` | 20 | 100 | yes, at most 100000 |
| `/providers` | 50 | 100 | yes |
| `/aliases` | 100 | 200 | yes |
| `/suggest` | 5 | 20 | no, `meta.offset` is always `0` |

`/catalog/issues` is not paginated. The provider default can be smaller than the number of creators in the catalog, so follow `meta.total_data`:

```
has_more = offset + limit < total_data
next_offset = offset + limit
```

Pages are read from the snapshot loaded at the time of each request. If the catalog is reloaded while you page, restart from the first page (see [Catalog revision and freshness](#catalog-revision-and-freshness)).

---

## Caching and conditional requests

Successful API `GET` responses under `/api/v1/` carry a representation-specific weak ETag and support `If-None-Match` (weak comparison, validator lists, and `*`). The validator covers the exact path, raw query, and canonical response data while excluding volatile request metadata. A validator for one filter, sort, or page therefore cannot validate a different representation. Treat it as opaque.

- A match returns `304` with no body and retains `ETag`, `Last-Modified`, `Cache-Control`, `Vary`, and `X-Cache` when present. `Content-Type` and `Content-Length` are omitted because the response has no body.
- Catalog data responses use `Cache-Control: public, max-age=300, stale-while-revalidate=60`; `/health`, `/catalog/health` and `/catalog/version` use `no-store`.
- `Last-Modified` reports the loaded catalog time. Conditional requests use `If-None-Match`; `If-Modified-Since` is not evaluated.
- Cache-eligible `GET` responses return `X-Cache: MISS` when response caching is disabled or on a cache miss, and `X-Cache: HIT` when served from cache. `/health`, `/catalog/health` and `/catalog/version` are excluded from server response caching.
- On response-cache hits, request metadata in `meta` is refreshed. Non-JSON transport errors normalized to the API envelope omit stale `Content-Length` and `Content-Encoding` headers.
- `Vary: Accept-Encoding` is set.
- Errors, including 422 validation results, and `POST` requests carry no ETag. The landing route (`/`) and optional Prometheus route (`/metrics`) are outside this contract.

---

## Catalog revision and freshness

These additive fields identify which catalog a server is using. Servers built before they were introduced do not provide them. The full definitions are in the [catalog identity contract](contracts/w7-catalog-identity.md).

`GET /api/v1/catalog/version` returns, inside the standard envelope:

| Field | Meaning |
|---|---|
| `server_version` | Version of the server build |
| `api_version` | REST contract version, currently `v1` |
| `catalog_revision` | 64 lowercase hex characters identifying the loaded providers, models and aliases. Unchanged across restarts and reloads of the same server build, catalog files and catalog scope |
| `generation` | Decimal string. Opaque and process-local; it changes on every server start and successful reload, even when content is identical |
| `loaded_at` | RFC 3339 time this process loaded the snapshot |
| `total_providers`, `total_models`, `total_aliases` | Counts in the loaded snapshot |

The same revision appears in these places:

- The `X-Catalog-Revision` response header on `/api/v1/` responses, including `200` (cache hit or miss), `304`, `400`, `404` and `422`. It is **not promised on `405`, `408`, `413`, `429` or `500`**. `/`, `/metrics`, `/openapi.json` and the documentation pages do not send it.
- `data.catalog_revision` on `GET /api/v1/catalog/health`, next to the existing quoted `etag`.

`GET /` and `GET /api/v1/health` also report `api_version`.

Use `catalog_revision` to detect catalog changes and compare it only for equality. Do not send it in `If-None-Match`; use the `ETag` returned for the specific URL. An endpoint whose data did not change can still return `304` with a new `X-Catalog-Revision`.

A revision or load time does not say the data is current:

- `loaded_at`, `Last-Modified` and `/stats` `last_updated` are load times of the running server.
- `last_verified` on a model is the date its record was last checked against sources. It can be absent.
- `/catalog/health` reports `oldest_last_verified`, `newest_last_verified` and `stale_verification_count` (records verified more than 90 days ago or without a date).

---

## Rate Limiting

Rate limiting is **disabled by default**. Setting `RATE_LIMIT_RPS` enables a per-client-IP limit over a one-second window across all routes; `OPTIONS` preflight requests are not counted. `RATE_LIMIT_RPS=0` rejects every counted request.

| Header | Sent on | Description |
|---|---|---|
| `X-RateLimit-Remaining` | Responses that passed the limiter | Requests remaining in the current window |
| `Retry-After` | `429` only | Whole seconds to wait, at least 1 |

Retry guidance: on `429`, wait at least `Retry-After` seconds, then retry with exponential backoff, jitter and a small attempt limit. Idempotent `GET` requests may also be retried after `408` or `5xx`. Do not retry `400`, `404`, `405`, `413` or a `422` validation result without changing the request.

Behind a reverse proxy, set `TRUST_PROXY_HEADERS=true` together with `TRUSTED_PROXY_IPS`, otherwise all clients share the proxy's limit. See the [deployment guide](deployment.md).

---

## Request ID

Pass a 1–128 character `X-Request-Id` using only ASCII letters, digits, `.`, `_`, `:`, or `-` to correlate logs with your trace ID. The server echoes a valid value in the response header; otherwise it generates one. CORS allows any origin for `GET` and `POST`, allows the `Content-Type`, `If-None-Match` and `X-Request-Id` request headers, and exposes `ETag`, `X-Request-Id`, `X-Cache`, `X-RateLimit-Remaining`, `Retry-After`, and `X-Catalog-Revision`.

## Identity and lookup

- The canonical reference is `provider/model-id`. `GET /models/{provider}/{id}` and `/compare` require it exactly and do not resolve aliases.
- `POST /validate` accepts a canonical id, a qualified reference or an alias. An unqualified id is accepted only when a single creator owns it; otherwise the result is `AMBIGUOUS_MODEL_ID` rather than an arbitrary choice.
- `validate` returns `canonical_id` as the unqualified model id. Pass `provider` in the request, or resolve the provider with `/models` or `/aliases`, when you need the qualified reference.
- `GET /aliases/{alias}` returns `alias`, `canonical_id` (the target as recorded in the catalog, usually unqualified) and `provider` (nullable). Percent-encode aliases that contain `/`.
- `/suggest` returns `id` and `provider` as separate fields.

## Filtering and sorting

`GET /models` and `/search` share these filters. Blank text filters are ignored. Omit numeric and boolean parameters instead of sending them empty, because an empty value returns 400.

| Parameter | Behavior |
|---|---|
| `provider`, `status` | Comma-separated, matches any value. Unknown values match nothing |
| `capability`, `modality_input`, `modality_output` | Comma-separated, every value must be present and the metadata must be `known` |
| `min_context` | Excludes models with unknown context |
| `max_input_price`, `max_output_price` | USD per million tokens, finite and non-negative; only models with comparable token pricing are considered |
| `pricing` | `available`, `unavailable` (missing or unverified), `free` (verified free), `paid`. Other values are ignored |
| `endpoint_family` | Matches the primary or a supported endpoint family. Unknown values match nothing |
| `decision` | `true` or `false`, native Decision API support |
| `query` (`/models`) | Case-insensitive substring of id or display name |
| `q` (`/search`) | Fuzzy match on id, display name and aliases, at most 256 characters; results are ranked by relevance and `sort`/`order` are ignored |
| `sort`, `order` | `provider`, `id`, `status`, `context_window`, `max_output_tokens`, `input_price`, `output_price`. Unknown fields use provider/ID ordering and any `order` other than `desc` is ascending |

Text filters are limited to 256 UTF-8 bytes and comma-separated filters to 32 entries. Exceeding a bound, or sending a non-numeric or negative number, returns `400 BAD_REQUEST`. Sorting is deterministic. Unknown limits sort first in ascending order; models without comparable token pricing sort last by price in both directions, and different currencies are grouped rather than compared.

## Unknown metadata and pricing

Unknown is never zero, free, false or active.

- Optional model fields are omitted from the JSON when absent. Read the matching state field: `context_window_state`, `max_output_tokens_state`, `modalities_state`, `capabilities_state` and `parameters_state` are `known`, `unknown` or `not_applicable`.
- A missing key in `capabilities` is not `false`.
- `pricing_state` is `published`, `free`, `unknown`, `not_published` or `not_applicable`. **Check it before using any number in `pricing`.** Some records keep historical `input: 0` and `output: 0` values while `pricing_state` is `unknown`; those are not free. Only `free` means verified free.
- `pricing` may be absent while `pricing_offers` carries typed prices. Each offer component states its meter, modality, unit, currency and conditions. Prices in different units (tokens, images, seconds, minutes, characters, pages, credits) are not interchangeable.
- The legacy `pricing.input` and `pricing.output` fields are per million tokens in `pricing.currency`.
- `status` can be `unknown`. Clients should tolerate new enum values.

## Comparison

`GET /compare?models=a/b,c/d` takes two to five distinct qualified references in at most 1024 bytes. Malformed references or counts return `400`; an unknown model returns `404 MODEL_NOT_FOUND`. `data` is `{ models, summary }`, with `models` in request order.

`summary.cheapest_input` and `summary.cheapest_output` are `null` when the models are not comparable, and `comparability_note` then explains why. `comparable_cost` is currently always `null`. A `null` price in `pricing_breakdown` is not a free price. `max_context_window` and `max_output_tokens` consider known values only.

## Native Decision APIs

Use `decision=true` or `endpoint_family=decisions`. The model's `decision_api` object describes native endpoints, primitives, availability and limits. Decision billing appears in `pricing_offers` and is not ordinary text generation pricing. See the [Decision API contract](contracts/w3-decision-api-and-web-compat.md).

---

## Endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/` | Landing metadata and documentation links |
| `GET` | `/openapi.json` | OpenAPI 3.1 document |
| `GET` | `/api/v1/health` | Server health and version |
| `GET` | `/api/v1/stats` | Catalog statistics |
| `GET` | `/api/v1/providers` | List all providers |
| `GET` | `/api/v1/providers/{id}` | Single provider detail |
| `GET` | `/api/v1/models` | List models with filtering, sorting, pagination |
| `GET` | `/api/v1/models/{provider}/{id}` | Single model detail |
| `GET` | `/api/v1/aliases` | List all aliases |
| `GET` | `/api/v1/aliases/{alias}` | Resolve a single alias |
| `POST` | `/api/v1/validate` | Validate a model identifier, parameters and modalities |
| `GET` | `/api/v1/search` | Fuzzy and filtered search across the catalog |
| `GET` | `/api/v1/suggest` | Fuzzy-match suggestions for a model string |
| `GET` | `/api/v1/compare` | Side-by-side comparison of two to five models |
| `GET` | `/api/v1/catalog/version` | Server and contract versions, catalog revision, generation, load time, counts |
| `GET` | `/api/v1/catalog/health` | Catalog freshness and coverage stats |
| `GET` | `/api/v1/catalog/issues` | Catalog data quality issues |
| `GET` | `/metrics` | Prometheus metrics (optional `metrics` feature) |

Full request/response schemas for each endpoint are available in the interactive docs at `/swagger-ui/` or `/scalar`.

---

## Prometheus Metrics

Available when the server is built with `--features metrics`. Scrape at `GET /metrics` (Prometheus text format 0.0.4).

| Metric | Type | Labels | Description |
|---|---|---|---|
| `http_requests_total` | Counter | `method`, `path`, `status` | Total HTTP requests |
| `http_request_duration_seconds` | Histogram | `method`, `path` | Request duration (buckets: 5ms–2.5s) |
| `catalog_models_total` | Gauge | — | Total models in the loaded catalog |
| `catalog_providers_total` | Gauge | — | Total providers in the loaded catalog |
| `catalog_aliases_total` | Gauge | — | Total aliases in the loaded catalog |
| `catalog_reloads_total` | Counter | `outcome` | Catalog load and reload attempts |
| `catalog_last_reload_timestamp_seconds` | Gauge | — | Time of the last successful load or reload |
| `cache_requests_total` | Counter | `result` | Cache hits, misses and errors |
| `rate_limit_events_total` | Counter | `outcome` | Allowed, limited and fallback decisions |

`path` uses the matched route template (e.g. `/api/v1/models/{provider}/{id}`) to avoid label cardinality explosion.

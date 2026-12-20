# API Contracts

This document summarizes the public REST contract. `/openapi.json` is generated from the registered Axum routes and is the detailed machine-readable reference.

Interactive API reference is available at `/swagger-ui` and `/scalar` when the server is running.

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
| `request_id` | `string` | Success responses | Echoes a valid bounded `X-Request-Id`, or a server-generated value; errors always return the ID in the response header |
| `execution_time_seconds` | `number` | When available | Wall-clock time from request receipt to response |
| `limit` | `integer` | Paginated endpoints only | Page size used |
| `offset` | `integer` | Paginated endpoints only | Number of items skipped |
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

### Error codes

| HTTP status | Code | Description |
|---|---|---|
| 400 | `BAD_REQUEST` | Malformed query parameters or request body; `/validate` also uses this for unsupported media types |
| 405 | `METHOD_NOT_ALLOWED` | Method is not supported for the route; `Allow` identifies supported methods |
| 404 | `NOT_FOUND` | Generic not-found |
| 404 | `MODEL_NOT_FOUND` | No model matches the given provider + id |
| 404 | `PROVIDER_NOT_FOUND` | No provider matches the given id |
| 404 | `ALIAS_NOT_FOUND` | No alias matches the given key |
| 408 | `REQUEST_TIMEOUT` | Request exceeded the 10-second server-side timeout |
| 413 | `PAYLOAD_TOO_LARGE` | Request body exceeds 64 KB |
| 422 | `VALIDATION_FAILED` | Validation request was processed, but `data.valid` is false; this is a business validation result, not a transport error |
| 429 | `RATE_LIMIT_EXCEEDED` | Per-IP request rate exceeded (when `RATE_LIMIT_RPS` is set) |
| 500 | `INTERNAL_SERVER_ERROR` | Unexpected server error |

---

## Pagination

List endpoints support offset pagination. Models and search default to `limit=20` and cap it at 100; `limit=0` uses the same default. Providers default to 50 and cap at 100; aliases default to 100 and cap at 200. Search suggestions are capped at 20. Offsets are zero-based; empty pages return an empty array and the total matching count.

| Parameter | Default | Description |
|---|---|---|
| `limit` | endpoint-specific | Number of items to return; endpoint limits above apply |
| `offset` | `0` | Number of items to skip |

The `meta` object on paginated responses includes `limit`, `offset`, and `total_data` so clients can determine if more pages exist:

```
has_more = offset + limit < total_data
next_offset = offset + limit
```

---

## Caching

API `GET` responses under `/api/v1/` use a representation-specific weak ETag and support `If-None-Match` (weak comparison, validator lists, and `*`). The validator includes the exact path, raw query, and canonical response data while excluding only volatile request metadata. A validator for one filter, sort, or page therefore cannot validate a different representation.

- A match returns `304` with no body and retains `ETag`, `Last-Modified`, `Cache-Control`, `Vary`, and `X-Cache` when present. `Content-Type` and `Content-Length` are omitted because the response has no body.
- Catalog data responses use `Cache-Control: public, max-age=300, stale-while-revalidate=60`; `/health` and `/catalog/health` use `no-store`.
- `Last-Modified` reports the loaded catalog time. Conditional requests use `If-None-Match`; `If-Modified-Since` is not evaluated.
- On response-cache hits, stale cached `Content-Length` is removed when response metadata is refreshed; Hyper may generate a new, accurate `Content-Length` from the final response body. Non-JSON transport errors normalized to the API envelope omit stale `Content-Length` and `Content-Encoding` headers.
- Successful cache-eligible `GET` responses return `X-Cache: MISS` when response caching is disabled (noop cache) or on a cache miss, and `X-Cache: HIT` when served from cache. `/health` and `/catalog/health` are excluded from response caching.
- `Vary: Accept-Encoding` is set.
- This validator applies only to `GET` routes under `/api/v1/`; the landing route (`/`) and optional Prometheus route (`/metrics`) are outside it.

---

## Rate Limiting

Rate limiting is **disabled by default**. When enabled via the `RATE_LIMIT_RPS` environment variable, the following headers are included in every response:

| Header | Description |
|---|---|
| `X-RateLimit-Remaining` | Requests remaining in the current 1-second window |
| `Retry-After` | Seconds to wait before retrying (only on `429` responses) |

---

## Request ID

Pass a 1–128 character `X-Request-Id` using only ASCII letters, digits, `.`, `_`, `:`, or `-` to correlate logs with your trace ID. The server echoes a valid value in the response header; otherwise it generates one. CORS allows this request header and exposes `ETag`, `X-Request-Id`, `X-Cache`, `X-RateLimit-Remaining`, and `Retry-After`.

## Filtering, identity, and commercial data

`GET /models` and `/search` support provider, lifecycle status, capabilities, input/output modalities, minimum context, maximum input/output price, pricing state, endpoint family, and native Decision API filters. Each text filter is limited to 256 UTF-8 bytes. The comma-separated provider, status, capability, and modality filters accept at most 32 entries. Blank filters are ignored. Search and suggestion `q` values are limited to 256 characters; search offsets above 100,000 and compare `models` values above 1,024 bytes return `400 BAD_REQUEST`. Comparison accepts two to five distinct provider-qualified model references. Numeric prices accept finite non-negative USD per-million-token values and only compare models with comparable token offers; unknown, non-applicable, and free remain distinct. Invalid numeric prices and overlong or over-cardinality inputs return `400 BAD_REQUEST`. Unknown status or endpoint-family values produce no matches; an unrecognized pricing value is ignored for backward compatibility. Unknown sort fields use provider/ID ordering, and unrecognized sort directions use ascending order. Sorting is deterministic; query relevance ranking takes precedence when `q` is supplied.

`POST /validate` maps malformed JSON, missing request fields, and unsupported media types to HTTP 400 `BAD_REQUEST` with the standard JSON error envelope. A request body over 64 KB returns HTTP 413 `PAYLOAD_TOO_LARGE`. A completed negative model validation remains HTTP 422 with `success=true`, structured issues, and `data.valid=false`.

Canonical references use `provider/model-id`. Unqualified IDs are accepted only when unambiguous. Alias resolution returns a canonical provider-qualified identity; ambiguity is reported rather than selecting an arbitrary creator. Native Decision API metadata is distinct from generic structured output or tool calling.

Pricing comparisons preserve offer billing mode, effective dates, currency, denomination, units, qualifiers, and conditional rates. `cheapest_input`/`cheapest_output` are absent when the included offers are not comparable; a null price is not a free price.

---

## Endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/v1/health` | Server health and version |
| `GET` | `/api/v1/stats` | Catalog statistics |
| `GET` | `/api/v1/providers` | List all providers |
| `GET` | `/api/v1/providers/{id}` | Single provider detail |
| `GET` | `/api/v1/models` | List models with filtering, sorting, pagination |
| `GET` | `/api/v1/models/{provider}/{id}` | Single model detail |
| `GET` | `/api/v1/aliases` | List all aliases |
| `GET` | `/api/v1/aliases/{alias}` | Resolve a single alias |
| `POST` | `/api/v1/validate` | Validate a model string |
| `GET` | `/api/v1/search` | Full-text search across the catalog |
| `GET` | `/api/v1/suggest` | Fuzzy-match suggestions for a model string |
| `GET` | `/api/v1/compare` | Side-by-side comparison of two to five models |
| `GET` | `/api/v1/catalog/health` | Catalog freshness and coverage stats |
| `GET` | `/api/v1/catalog/issues` | Catalog data quality issues |
| `GET` | `/metrics` | Prometheus metrics (optional `metrics` feature) |

Full request/response schemas for each endpoint are available in the interactive docs at `/swagger-ui` or `/scalar`.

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

`path` uses the matched route template (e.g. `/api/v1/models/{provider}/{id}`) to avoid label cardinality explosion.

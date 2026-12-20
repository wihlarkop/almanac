# Wave 5 API contract audit

Base reviewed: `3df04eb4054183efa908b0119280b65d12cef4f2` (Wave 4.3 merge).

This audit records source/documentation alignment for BE-13. It is not a live deployment or production API verification.

| Surface | Registered route | Contract points documented | Compatibility disposition |
| --- | --- | --- | --- |
| Landing and observability | `/`, `/health`, `/catalog/health`, `/stats`, optional `/metrics` | Landing metadata; dynamic health; catalog statistics; optional Prometheus text response | Additive clarification; optional metrics route is included in OpenAPI when enabled |
| Model catalog | `/models`, `/models/{provider}/{id}` | Shared filter bounds, blank/default behavior, default/max pagination, sort fallback, stable ties, pricing-state semantics, native decision filter | Blank filters and `limit=0` preserve defaults; unknown sort falls back to provider/ID and unknown order to ascending; finite/non-negative price and input-bound checks remain |
| Providers and aliases | `/providers`, `/providers/{id}`, `/aliases`, `/aliases/{alias}` | Creator attribution and canonical provider-qualified alias targets | Ambiguous unqualified identities fail closed |
| Search and suggestions | `/search`, `/suggest` | Shared model-filter bounds and validation, query bounds, relevance ranking, limits, alias attribution, pagination | `/search` reuses model filter validation; q relevance ranking remains primary; malformed bounded/numeric inputs return structured errors |
| Validation | `/validate` | Provider-qualified IDs, ambiguity, unknown vs unsupported metadata, JSON rejection and oversized-body semantics | JsonRejection, including unsupported media type, remains HTTP 400; oversized body is 413; completed negative validation remains HTTP 422 with `success=true`, `data.valid=false` |
| Comparison | `/compare` | 2–5 qualified IDs, typed offers, date windows, and fail-closed cheapest values | No cross-unit or cross-currency comparison |
| Errors and methods | All routes | JSON error codes, 405 `Allow`, request IDs, body-size and timeout statuses | Error status semantics retained; non-JSON rejections normalized |
| Conditional GET | `GET` routes under `/api/v1/` | Representation-specific weak ETag; exact path/query and canonical body; weak/list/wildcard matching; bodyless 304 | Fixes catalog-wide validators that could incorrectly validate filtered or paginated responses; `/` and optional `/metrics` are excluded |
| OpenAPI | `/openapi.json`, `/swagger-ui`, `/scalar` | Route schemas, parameters, response and error semantics | Generated OpenAPI remains the source for operation-level details |

## Breaking-change review

Valid requests and successful payload fields remain compatible. Observable behavior changes and preserved fallbacks are:

- Overlong filter text, filter lists above 32 entries, and non-finite or negative numeric price bounds return `400 BAD_REQUEST`. Blank filters are ignored and `limit=0` still selects the default. Legacy enum behavior is preserved: unknown lifecycle/endpoint values return no matches, unrecognized pricing filters are ignored, unknown sort fields fall back to provider/ID ordering, and unknown sort directions act as ascending.
- `/validate` continues mapping all `JsonRejection` cases, including unsupported media types, to `400 BAD_REQUEST`; bodies over 64 KB are rejected with 413. Changing unsupported media types to 415 would be an externally visible behavior change and remains outside this repair.
- Provider/model identities that disagree with the supplied provider now return HTTP 422 with a structured `PROVIDER_MISMATCH`; ambiguous unqualified IDs remain unresolved instead of selecting an arbitrary creator.
- Invalid `X-Request-Id` values (empty, over 128 characters, or outside the allowed ASCII set) are replaced by a generated ID. Non-JSON transport errors are normalized to the existing JSON envelope while preserving the HTTP status and `Allow` on 405.
- ETags change from catalog-wide validators to representation-specific weak validators. Clients should treat them as opaque and send them only with the corresponding URI and query. `Last-Modified` remains available from the loaded catalog time; stale cached `Content-Length` is removed when response metadata is refreshed (Hyper may emit a new, accurate `Content-Length` from the final body), 304 responses omit `Content-Type` and `Content-Length`, and normalized non-JSON errors omit stale `Content-Length`/`Content-Encoding`. Health routes use `Cache-Control: no-store` and remain excluded from response caching, while cache-eligible `GET` responses return `X-Cache: MISS` when using the noop cache.

Negative model validation remains HTTP 422 with the established envelope. OpenAPI response-header and shared transport-response declarations are additive; the inaccurate `/validate` 415 declaration is removed to match the established 400 mapping. No catalog record or provider data is changed.

## Evidence limits

This audit reviewed route registrations, handlers, and generated-spec source declarations at the integrated candidate. Generated OpenAPI runtime output, local API behavior, build, tests, and production deployment were not executed before independent ChatGPT SOURCE GO. QA #54 manual acceptance is **NOT RUN**. The independent exact-HEAD source review remains pending.

# Catalog Identity Contract

Clients and operators can identify exactly which catalog a server is using, and which server build and REST contract produced a response. Everything here is additive to `/api/v1`.

## Identities

| Field | Source | Meaning | Changes when |
|---|---|---|---|
| `catalog_revision` | `AppState.etag` without its surrounding quotes | Content identity of the loaded catalog, 64 lowercase hex characters | Any loaded provider, model or alias data changes |
| `generation` | `CatalogSnapshot.generation` | Opaque, process-local publication counter, sent as a decimal string | Every server start and every successful reload, even when content is identical |
| `server_version` | `almanac-server` crate version | Server build version, also OpenAPI `info.version` and `version` in `/api/v1/health` | A new server release is deployed |
| `api_version` | `API_CONTRACT_VERSION` in `server/src/response.rs` | REST contract version, currently `v1` | A breaking contract ships under a new path prefix |

`loaded_at` accompanies them. It is the RFC 3339 time at which this process loaded the snapshot, not the time the catalog content was last edited or verified.

## Stability guarantees

- `catalog_revision` is the SHA-256 of a canonical JSON document holding all loaded providers, models and aliases. Records are ordered by identity and object keys are sorted, so file enumeration order does not affect it.
- Restarting or reloading the same server build with the same catalog files and the same catalog scope keeps `catalog_revision` unchanged.
- The hash covers the catalog as the server parsed it. YAML comments and formatting do not affect it. A catalog scope does, because it changes which records are loaded. A server release that adds or changes catalog fields can also produce a new revision for the same files.
- `catalog_revision` has no ordering. Two values can only be compared for equality.
- `generation` can only be compared for equality within one server process. Do not store it, order by it, or compare it between replicas. It can exceed the range of a 64-bit integer, which is why it is a string.
- An unchanged `catalog_revision` says nothing about whether provider facts are still current. Use `last_verified` and `/api/v1/catalog/health` for freshness.

## Where it is exposed

### `GET /api/v1/catalog/version`

```json
{
  "success": true,
  "message": "OK",
  "data": {
    "server_version": "0.27.0",
    "api_version": "v1",
    "catalog_revision": "3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f",
    "generation": "340282366920938463463374607431768211",
    "loaded_at": "2026-05-03T00:00:00Z",
    "total_providers": 62,
    "total_models": 817,
    "total_aliases": 120
  },
  "meta": { "timestamp": "2026-05-03T00:00:01Z" },
  "error": null
}
```

The values above are illustrative. The response uses `Cache-Control: no-store`, so clients and shared caches do not hold on to an old identity.

### `X-Catalog-Revision` response header

```
X-Catalog-Revision: 3f5a0c2d9e8b7a6f5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f
```

The header names the snapshot that served the request. The snapshot is selected once per request and shared with the response cache and the handler, so a concurrent reload cannot make the header disagree with the body.

| Response under `/api/v1/` | Header |
|---|---|
| `200`, including `X-Cache: HIT` and `MISS` | Present |
| `304` | Present |
| `400`, `404`, `422` | Present |
| `405`, `408`, `413`, `429`, `500` | Not guaranteed, because these can be produced outside the snapshot-aware part of the request path |

`/`, `/metrics`, `/openapi.json` and the interactive documentation pages do not send it. The header is listed in `Access-Control-Expose-Headers`, so browser code can read it.

### `GET /api/v1/catalog/health`

`data.catalog_revision` is added. The existing `data.etag` field is unchanged and holds the same hash wrapped in double quotes.

### `api_version` in existing responses

`GET /` and `GET /api/v1/health` also report `api_version` next to their existing `version` field.

## Relation to ETag and the response cache

- The HTTP `ETag` header is a weak validator for one representation. It covers the path, query and response data, so it differs between endpoints and filters. Send it back in `If-None-Match`. Never send `catalog_revision` there.
- `ETag` and `catalog_revision` answer different questions. After a catalog change, an endpoint whose data did not change can still return `304`, with the new `X-Catalog-Revision`.
- Response cache keys, in memory or in Redis, contain both `generation` and the catalog hash. A cached body is therefore only reused for the snapshot that produced it, and the header is set after the cache lookup from that same snapshot.

## Example uses

Detect a catalog change by comparing a stored revision:

```bash
curl -s http://localhost:8080/api/v1/catalog/version
```

If `data.catalog_revision` differs from the stored value, refresh local data. The same check works on the `X-Catalog-Revision` header of any ordinary request. When reading several pages, compare the header across pages to detect a reload that happened between them.

To check that replicas serve the same catalog, compare `catalog_revision` across them and ignore `generation`.

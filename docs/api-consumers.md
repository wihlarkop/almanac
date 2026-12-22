# API consumer guide

Copy and paste examples for the Almanac REST API. The full rules are in [API contracts](api-contracts.md) and in the OpenAPI document served at `/openapi.json`. There is no official SDK; any HTTP client works.

Almanac serves catalog metadata. It does not call model providers, and a positive validation does not prove that a provider will accept a request.

## Base URL

The examples use a self-hosted server. Point `ALMANAC_BASE_URL` at the deployment you use.

```bash
export ALMANAC_BASE_URL=http://localhost:8080
```

## Self-hosting

```bash
docker run --rm -p 8080:8080 ghcr.io/wihlarkop/almanac:latest
```

The image bundles a catalog, which can be older than the source repository. To run from a checkout instead:

```bash
cargo run --locked -p almanac-server
```

| Variable | Purpose |
| --- | --- |
| `PORT` | HTTP port, default `8080` |
| `DATA_DIR` | Directory holding `providers/`, `models/` and `aliases.yaml`, default `.` |
| `RATE_LIMIT_RPS` | Optional per-IP request limit, disabled when unset |
| `TRUST_PROXY_HEADERS`, `TRUSTED_PROXY_IPS` | Client IP detection behind a trusted proxy |
| `CACHE_BACKEND`, `CACHE_TTL_SECS`, `REDIS_URL` | Optional response caching |
| `CATALOG_SCOPE_FILE`, `CATALOG_INCLUDE_*`, `CATALOG_EXCLUDE_*` | Expose part of the catalog |

On Unix, send `SIGHUP` to reload the catalog from `DATA_DIR`. A failed reload keeps the previous snapshot. See the [deployment guide](deployment.md) for platforms and operations.

## curl

```bash
# Model discovery, one page at a time
curl "$ALMANAC_BASE_URL/api/v1/models?provider=openai&status=active&limit=20&offset=0"

# Lookup by canonical provider and id (aliases are not resolved here)
curl "$ALMANAC_BASE_URL/api/v1/models/openai/gpt-4o"

# Resolve an alias, then look up the returned provider and canonical_id
curl "$ALMANAC_BASE_URL/api/v1/aliases/claude-opus-4"

# Fuzzy search and suggestions
curl "$ALMANAC_BASE_URL/api/v1/search?q=claude&limit=5"
curl "$ALMANAC_BASE_URL/api/v1/suggest?q=gpt4o&limit=5"

# Compare two to five models
curl "$ALMANAC_BASE_URL/api/v1/compare?models=openai/gpt-4o,anthropic/claude-opus-4-7"

# Native Decision API models
curl "$ALMANAC_BASE_URL/api/v1/models?decision=true&limit=10"

# Catalog statistics, quality and identity
curl "$ALMANAC_BASE_URL/api/v1/stats"
curl "$ALMANAC_BASE_URL/api/v1/catalog/health"
curl "$ALMANAC_BASE_URL/api/v1/catalog/version"

# Validate. HTTP 422 means "processed, not valid", so do not pass --fail
curl -i -X POST "$ALMANAC_BASE_URL/api/v1/validate" \
  -H "content-type: application/json" \
  -d '{"model":"gpt-4o","provider":"openai","parameters":{"temperature":0.7}}'
```

### Conditional requests

```bash
URL="$ALMANAC_BASE_URL/api/v1/models/openai/gpt-4o"

# Save the ETag
ETAG=$(curl -sS -D - -o model.json "$URL" | tr -d '\r' | awk 'tolower($1)=="etag:" {print $2}')

# 304 with an empty body while this representation is unchanged
curl -sS -o /dev/null -w "%{http_code}\n" -H "If-None-Match: $ETAG" "$URL"
```

An ETag belongs to one path and query. Keep one per URL.

## JavaScript (fetch)

```js
const BASE_URL = 'http://localhost:8080';
const etags = new Map(); // url -> { etag, body }
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function request(path, init = {}, attempts = 4) {
  const url = `${BASE_URL}${path}`;
  const isGet = (init.method ?? 'GET') === 'GET';
  const cached = isGet ? etags.get(url) : undefined;

  for (let attempt = 1; ; attempt += 1) {
    const response = await fetch(url, {
      ...init,
      headers: { ...init.headers, ...(cached && { 'If-None-Match': cached.etag }) },
      signal: AbortSignal.timeout(10_000),
    });

    if (response.status === 429 && attempt < attempts) {
      const retryAfter = Number(response.headers.get('retry-after')) || 1;
      await sleep(retryAfter * 1000 * 2 ** (attempt - 1) + Math.random() * 250);
      continue;
    }
    if (response.status === 304 && cached) return cached.body;

    const body = await response.json();
    // 422 from /validate is a success envelope with data.valid === false.
    if (!body.success) {
      throw new Error(`${response.status} ${body.error?.code}: ${body.message}`);
    }
    const etag = response.headers.get('etag');
    if (isGet && etag) etags.set(url, { etag, body });
    return body;
  }
}

// Read every page
async function allProviders() {
  const items = [];
  let total = Infinity;
  while (items.length < total) {
    const { data, meta } = await request(`/api/v1/providers?limit=100&offset=${items.length}`);
    total = meta.total_data;
    if (data.length === 0) break;
    items.push(...data);
  }
  return items;
}

console.log((await allProviders()).length);

// Alias to model
const { data: target } = await request(`/api/v1/aliases/${encodeURIComponent('claude-opus-4')}`);
if (target.provider) {
  const id = target.canonical_id.startsWith(`${target.provider}/`)
    ? target.canonical_id.slice(target.provider.length + 1)
    : target.canonical_id;
  const { data: model } = await request(
    `/api/v1/models/${encodeURIComponent(target.provider)}/${encodeURIComponent(id)}`,
  );
  console.log(model.display_name);
}

// Validate
const { data: result } = await request('/api/v1/validate', {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ model: 'gpt-4o', provider: 'openai' }),
});
console.log(result.valid, result.errors, result.warnings);
```

This snippet uses top-level `await`, so run it as an ES module.

## Python (requests)

```python
import random
import time
from urllib.parse import quote

import requests

BASE_URL = "http://localhost:8080"
session = requests.Session()
etags = {}  # url -> (etag, body)


def request(method, path, attempts=4, **kwargs):
    url = f"{BASE_URL}{path}"
    cached = etags.get(url) if method == "GET" else None
    headers = dict(kwargs.pop("headers", {}))
    if cached:
        headers["If-None-Match"] = cached[0]

    for attempt in range(1, attempts + 1):
        response = session.request(method, url, headers=headers, timeout=10, **kwargs)
        if response.status_code != 429 or attempt == attempts:
            break
        retry_after = int(response.headers.get("Retry-After", "1"))
        time.sleep(retry_after * 2 ** (attempt - 1) + random.random() / 4)

    if response.status_code == 304 and cached:
        return cached[1]

    body = response.json()
    # Do not call raise_for_status() first: 422 from /validate is a normal result.
    if not body["success"]:
        raise RuntimeError(f"{response.status_code} {body['error']['code']}: {body['message']}")
    if method == "GET" and "ETag" in response.headers:
        etags[url] = (response.headers["ETag"], body)
    return body


page = request("GET", "/api/v1/models?provider=openai&limit=5")
print(page["meta"]["total_data"], [m["id"] for m in page["data"]])

target = request("GET", f"/api/v1/aliases/{quote('claude-opus-4', safe='')}")["data"]
print(target["provider"], target["canonical_id"])

result = request("POST", "/api/v1/validate", json={"model": "gpt-4o", "provider": "openai"})["data"]
print(result["valid"], result["errors"], result["warnings"])
```

## Reading metadata safely

Absent fields are unknown, not zero or false. Check the state before using a value.

```js
// Returns null when a per-token input price is not established.
function inputPricePerMillion(model) {
  const { pricing_state: state, pricing } = model;
  if (state === 'free') return { amount: 0, currency: pricing?.currency ?? null };
  if (state !== 'published' || !pricing) return null;
  return { amount: pricing.input, currency: pricing.currency };
}
```

A `published` model can also be priced through `pricing_offers`, or in another unit such as per image or per second, in which case the legacy token fields may not describe the price. Read each offer's meter and unit, and do not rank prices with different units. For comparisons, rely on `summary.cheapest_input`, `summary.cheapest_output` and `summary.comparability_note`.

## Catalog identity and freshness

`GET /api/v1/catalog/version` and the `X-Catalog-Revision` header tell you which catalog answered:

```js
const { data: version } = await request('/api/v1/catalog/version');
// { server_version, api_version, catalog_revision, generation, loaded_at,
//   total_providers, total_models, total_aliases }
```

When `catalog_revision` changes, refresh anything you derived from earlier responses. Compare the header across pages to detect a reload between them. The header is not promised on `405`, `408`, `413`, `429` or `500` responses. Ignore `generation` when comparing servers.

A new revision or load time does not mean records were re-verified; use each model's `last_verified` and `sources`. Servers older than this feature return `404` for the version endpoint. Details are in the [catalog identity contract](contracts/w7-catalog-identity.md).

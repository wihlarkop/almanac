# Deployment & Operations Guide

Almanac ships as a single static Rust binary and a `scratch`-based Docker image. The catalog (`models/`, `providers/`, `aliases.yaml`, `schema/`) is embedded in the image — no database or Redis server is required for standalone operation.

- **Docker image:** `ghcr.io/wihlarkop/almanac`
- **Server health (liveness):** `GET /api/v1/health` (`Cache-Control: no-store`)
- **Catalog health (coverage/freshness):** `GET /api/v1/catalog/health` (`Cache-Control: no-store`)
- **Optional metrics (compile-time feature `metrics`):** `GET /metrics`
- **Default port:** `8080`

> **Verification boundary:** The platform configurations below (Docker, Render, Fly.io, Railway, Google Cloud Run) are **documented examples**, not verified live deployments. Always verify configuration against your own environment before public traffic.

---

## Standalone vs. Redis Operation

- **Standalone (default, no Redis):** Set `CACHE_BACKEND=memory` (or `none`) and `RATE_LIMIT_BACKEND=memory`. Zero external services are required.
- **With optional Redis:** Set `REDIS_URL` along with `CACHE_BACKEND=redis` and/or `RATE_LIMIT_BACKEND=redis`.
  - If `REDIS_URL` is unset or Redis fails during startup, Almanac logs a warning without leaking the URL and falls back to `noop` cache or bounded in-memory rate limiting.
  - The initial Redis connections have a 5 second deadline that covers all retries. When it expires, the same fallback applies and the server starts. The fallback chosen at startup stays in place until the next restart. A connection that was established at startup still reconnects automatically after a later outage.
  - At runtime, Redis cache operations use bounded timeouts and treat incompatible/corrupted entries as cache misses. Redis rate-limit failures degrade to a bounded local in-memory rate limiter instead of unconditionally failing open.

---

## Environment Variables

| Variable | Default | Description |
|---|---|---|
| `PORT` | `8080` | TCP port the server listens on |
| `DATA_DIR` | `.` | Directory containing `models/`, `providers/`, `aliases.yaml`. May itself be a symlink to a release directory, but nothing inside the catalog may be a link |
| `RUST_LOG` | `almanac_server=info,server=info,tower_http=warn` | Log level filter (`tracing` syntax). Startup, Redis and reload events use the target `server`, so include `server=info` when overriding. The published image sets `almanac_server=info,server=info,tower_http=info` |
| `LOG_FORMAT` | _(unset)_ | Set to `json` for structured JSON logs (recommended in production) |
| `RATE_LIMIT_RPS` | _(unset)_ | Max requests per second per client IP. Unset = rate limiting disabled |
| `RATE_LIMIT_BACKEND` | `memory` | `memory` or `redis`. Degrades to bounded local `memory` limiter if Redis is unavailable. An unrecognized value logs a warning and uses `memory` |
| `REDIS_URL` | _(unset)_ | Optional Redis connection string (`redis://` or `rediss://`) for caching and rate limiting |
| `TRUST_PROXY_HEADERS` | _(unset)_ | Set to `true` only behind a reverse proxy/load balancer you control |
| `TRUSTED_PROXY_IPS` | _(unset)_ | Required with `TRUST_PROXY_HEADERS=true`: comma-separated IPs or CIDRs (IPv4/IPv6) for immediate trusted peers. `X-Forwarded-For` is ignored if this list is absent or empty; `X-Real-IP` is not used |
| `CACHE_BACKEND` | `none` | `none`, `memory`, or `redis` (lowercase). An unrecognized value logs a warning and uses `none` |
| `CACHE_TTL_SECS` | `300` | Cache time-to-live in seconds (`0` disables caching and emits `X-Cache: MISS`) |
| `CATALOG_INCLUDE_PROVIDERS` | _(unset)_ | Comma-separated provider IDs to include (e.g. `openai,anthropic`) |
| `CATALOG_EXCLUDE_PROVIDERS` | _(unset)_ | Comma-separated provider IDs to exclude |
| `CATALOG_INCLUDE_MODELS` | _(unset)_ | Comma-separated `provider/model-id` references to include (e.g. `openai/gpt-4o`) |
| `CATALOG_EXCLUDE_MODELS` | _(unset)_ | Comma-separated `provider/model-id` references to exclude |
| `CATALOG_SCOPE_FILE` | _(unset)_ | Path to a YAML scope file for fine-grained catalog filtering |

---

## Security, Proxy Boundaries & Resource Limits

- **Direct deployments:** Leave `TRUST_PROXY_HEADERS` unset (or `false`). Client-supplied forwarding headers are ignored; rate limiting keys on the direct socket peer IP.
- **Single or multi-proxy deployments:** Set `TRUST_PROXY_HEADERS=true` **and** set `TRUSTED_PROXY_IPS` to the IP(s) or CIDR(s) of your immediate reverse proxy/load balancer (IPv4 or IPv6). Every `X-Forwarded-For` header instance is read in wire order and evaluated from the socket peer toward the client. The chain must contain only valid IP addresses; any malformed hop makes Almanac use the socket peer. Each trusted proxy must sanitize client-supplied forwarding headers and append the address of its direct upstream peer exactly once. Configure all proxy hops that can appear in the chain; the first untrusted address from the trusted side is the rate-limit client. Direct clients that bypass the proxy cannot spoof forwarding headers.
- **Request limits:** Request bodies are capped at **64 KB** (returns `413 PAYLOAD_TOO_LARGE`, including streamed/chunked bodies without `Content-Length`). Server-side request timeout is **10 seconds** (returns `408 REQUEST_TIMEOUT`).
- **Cache bounds:** `MemoryCache` enforces explicit max entry count, max total bytes, and max single-entry size, purging expired entries and evicting oldest entries when full. Cache keys include a response-format version so entries from older server representations are not reused.
- **Rate-limiter bounds:** `MemoryRateLimiter` caps tracked client IPs (default `50,000`), pruning expired windows and evicting oldest entries when at capacity. Responses return deterministic `Retry-After` (`>= 1` second).
- **Sensitive data:** `REDIS_URL` credentials are never printed in startup or runtime logs.

---

## Health, Metrics, Reload & Graceful Shutdown

- **Health checks:**
  - `GET /api/v1/health` returns `200 OK` with server version and loaded catalog counts (`Cache-Control: no-store`).
  - `GET /api/v1/catalog/health` returns catalog coverage and freshness (`Cache-Control: no-store`).
  - `GET /api/v1/catalog/version` returns the identity of the loaded catalog snapshot (`Cache-Control: no-store`).
  - These three endpoints are excluded from response caching.
- **Prometheus metrics (optional):** Build with `--features metrics` to expose `GET /metrics`. Route labels use matched Axum templates only (`unmatched` for unknown paths) to keep cardinality bounded. Includes request totals/durations, cache outcomes, rate-limit outcomes, and catalog reload counters.
- **Catalog reload (`SIGHUP` on Unix):** Sending `SIGHUP` reloads the catalog on a single dedicated worker with one bounded pending slot. Startup and reload apply the same integrity checks: links or misplaced YAML files, unreadable or malformed files, empty catalog directories, duplicate identities, dangling or ambiguous references, contradictory lifecycle or pricing state, and files that change while they are read fail the whole load. To update a live catalog, switch `DATA_DIR` as a symlink between complete release directories. An in-place update that pauses during the load, without a Git lock, can go undetected. See [Catalog Reload and Rollback](operations/catalog-rollback.md) for the rules, the procedure and the Docker mount it needs. A failed or 30 second timed-out reload preserves the last-known-good snapshot and logs the error without downtime; after a slow worker completes, later reloads can proceed. Timed-out results cannot publish. Cache keys include a process-local snapshot generation and the catalog revision hash (`etag`), so content that returns to an earlier hash or unchanged content with refreshed metadata cannot reuse a previous snapshot's response.
- **Graceful shutdown:** Handles `SIGINT` (`Ctrl+C`) and `SIGTERM` (Unix). HTTP draining is limited to 30 seconds and the SIGHUP handler gets a 2 second stop deadline; requests exceeding the drain deadline may be terminated.
- **Windows development:** Supported for local development and testing; Unix-only signals (`SIGHUP`, `SIGTERM`) are compiled only on `#[cfg(unix)]`.

---

## Deployment Examples

### Docker (self-hosted / VPS)

Note: the published image uses `FROM scratch` and does **not** contain a shell, `curl`, or `wget`. Run health probes from the host or an external orchestrator rather than `CMD wget` inside the container.

```bash
docker run -d \
  --name almanac \
  -p 8080:8080 \
  -e LOG_FORMAT=json \
  -e RUST_LOG=almanac_server=info,tower_http=info,server=info \
  -e CACHE_BACKEND=memory \
  -e RATE_LIMIT_RPS=10 \
  --restart unless-stopped \
  ghcr.io/wihlarkop/almanac:latest
```

External probe:

```bash
curl -sf http://127.0.0.1:8080/api/v1/health
```

### Render (example)

1. Go to [dashboard.render.com](https://dashboard.render.com) → **New** → **Web Service**
2. Connect your repository with Runtime **Docker**, Branch `main`, Port `8080`, Health Check Path `/api/v1/health`
3. Example environment variables:

```
LOG_FORMAT=json
RUST_LOG=almanac_server=info,tower_http=info,server=info
CACHE_BACKEND=memory
RATE_LIMIT_RPS=10
```

### Fly.io (example)

```bash
fly launch --image ghcr.io/wihlarkop/almanac:latest --name almanac --port 8080
fly secrets set LOG_FORMAT=json CACHE_BACKEND=memory RATE_LIMIT_RPS=10
fly deploy --image ghcr.io/wihlarkop/almanac:latest
```

### Railway (example)

Deploy from image `ghcr.io/wihlarkop/almanac:latest` with:

```
PORT=8080
LOG_FORMAT=json
CACHE_BACKEND=memory
RATE_LIMIT_RPS=10
```

### Google Cloud Run (example)

```bash
gcloud run deploy almanac \
  --image ghcr.io/wihlarkop/almanac:latest \
  --platform managed \
  --region us-central1 \
  --port 8080 \
  --allow-unauthenticated \
  --set-env-vars LOG_FORMAT=json,CACHE_BACKEND=memory,RATE_LIMIT_RPS=10
```

To keep one instance warm:

```bash
gcloud run services update almanac --min-instances 1
```

---

## Build from Source

Requires Rust 1.100.1+.

```bash
git clone https://github.com/wihlarkop/almanac.git
cd almanac
cargo build --release --locked -p almanac-server
# Optional Prometheus metrics:
# cargo build --release --locked -p almanac-server --features metrics
./target/release/server
```

The binary expects `models/`, `providers/` and `aliases.yaml` in `DATA_DIR` (defaults to `.`).

---

## Verifying a Deployment

```bash
curl -sf http://localhost:8080/api/v1/health
```

Expected response shape, without the `meta` and `error` fields (exact counts depend on the loaded catalog snapshot):

```json
{
  "success": true,
  "message": "OK",
  "data": {
    "status": "ok",
    "version": "0.27.0",
    "api_version": "v1",
    "total_models": 1232,
    "total_providers": 90,
    "total_aliases": 331
  }
}
```

---

## Rollback & Troubleshooting

- **Catalog rollback:** Switch `DATA_DIR` back to the last good release directory, or restore `providers/`, `models/` and `aliases.yaml` to a known-good Git revision, then send `SIGHUP` or restart, and confirm `catalog_revision` at `GET /api/v1/catalog/version`. See [Catalog Reload and Rollback](operations/catalog-rollback.md).
- **Image rollback:** Pin and redeploy the previous release tag (e.g. `ghcr.io/wihlarkop/almanac:vX.Y.Z`) instead of `:latest`.
- **Failed `SIGHUP` reload:** Check the logs for `catalog reload failed`, which includes the file and cause. The server continues serving the previous valid snapshot. Fix the YAML under `DATA_DIR`, validate with `almanac-validator`, and send `SIGHUP` again.
- **Unexpected `429 RATE_LIMIT_EXCEEDED`:** Confirm `TRUST_PROXY_HEADERS` and `TRUSTED_PROXY_IPS` match your proxy topology so all clients are not collapsed into a single proxy IP.
- **Redis unreachable:** Check that `REDIS_URL` uses the correct scheme (`redis://` or `rediss://`). Almanac degrades safely to `noop` cache / bounded local rate limiting and keeps serving catalog requests.
- **Startup fails with missing catalog path:** Verify `DATA_DIR` contains `providers/`, `models/`, and `aliases.yaml` readable by UID `10001`.
- **Startup or reload fails with `is being updated`:** Files changed during the load, or Git holds the `index.lock` named in the message. Load again after the update has finished. If no Git process is running, the lock is stale and can be removed.
- **Startup or reload fails with `catalog integrity check failed`:** The message lists up to 20 problems with file and identity. The checks cover the complete catalog under `DATA_DIR`, before catalog scoping.

---

## Production Checklist

- [ ] `LOG_FORMAT=json` set for structured logs
- [ ] Health check configured against `GET /api/v1/health` (external probe for `FROM scratch`)
- [ ] `CACHE_BACKEND=memory` (or `redis` if running a shared Redis instance)
- [ ] `RATE_LIMIT_RPS` configured for public-facing deployments
- [ ] `TRUST_PROXY_HEADERS=true` set **only** behind a trusted proxy, paired with `TRUSTED_PROXY_IPS` where applicable
- [ ] Releases pinned by immutable tag/digest for easy rollback

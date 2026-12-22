# Production Readiness TODO

These items are intentionally deferred from the first production-readiness batch.

- [x] Add JSON log mode for production, controlled by an environment variable.
- [x] Add Prometheus metrics endpoint for request counts, latency, status codes, and catalog counts.
- [x] Add optional source URL reachability checks for catalog validation.
- [x] Add generated catalog summary report.
- [x] Add API changelog and response-contract documentation.
- [x] Add dependency license policy with `cargo-deny`.
- [x] Add application-level rate limiting with a cloneable Axum-compatible limiter, or enforce it at the edge/proxy.
- [ ] Add deployment blueprint for the chosen host. ([docs/deployment.md](docs/deployment.md) has unverified platform examples only.)
- [x] Add load tests or benchmarks for `/v1/models`, `/v1/validate`, and `/v1/suggest`. (Documented measurement in [docs/benchmarks/be14-api-baseline.md](docs/benchmarks/be14-api-baseline.md) and the PR #109 receipt; no load test harness is committed.)
- ~~Add generated SDK workflow after OpenAPI schema stabilizes.~~ Removed: official SDKs are out of scope (owner decision).

---

# Roadmap

## SDK Clients

Out of scope by owner decision. Almanac does not generate, publish or maintain official SDKs. The public REST API and OpenAPI document stay available for community clients.

- ~~Generate and publish a Python client (`almanac-client`)~~ removed
- ~~Generate and publish a TypeScript client (`@almanac/client`)~~ removed
- ~~Auto-regenerate clients on OpenAPI schema changes~~ removed

## Website / UI
- [x] Build a static frontend (Next.js or Astro) for browsing, filtering, and comparing models visually
- [x] Deploy to a subdomain (e.g. almanac.dev or via Cloudflare Pages)
- [x] Add model detail pages, provider pages, and a pricing comparison table

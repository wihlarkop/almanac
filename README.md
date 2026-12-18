# Almanac

**An open-source AI model catalog and REST API for developers.**

Discover first-party AI models, look up canonical model identifiers, check capabilities and lifecycle status, and compare documented pricing through a single API.

[![CI](https://github.com/wihlarkop/almanac/actions/workflows/validate.yml/badge.svg)](https://github.com/wihlarkop/almanac/actions/workflows/validate.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Quick start](#quick-start) · [API reference](#api-reference) · [Catalog](#catalog) · [Scraper](#scraper) · [Deployment](docs/deployment.md)

## Catalog at a glance

| Models | Model creators | Aliases | Native Decision API models |
| ---: | ---: | ---: | ---: |
| 1,232 | 90 | 331 | 32 |

*Wave 4.3 merged on December 18, 2026. Counts describe the catalog snapshot in this source revision, not live API availability or independently verified current pricing. The native Decision API count spans 15 creators. Use `GET /api/v1/stats` for statistics from your running instance.*

## What Almanac provides

- **Discovery:** search and filter language, image, video, audio, speech, music, embedding, 3D and native decision models.
- **Model metadata:** canonical IDs, aliases, context and output limits, modalities, supported parameters and endpoint families.
- **Lifecycle tracking:** active, deprecating, deprecated, retired and unknown states, with documented successors where available.
- **Pricing:** token-based and other typed billing offers, with commercial conditions and explicit unknown/free distinctions.
- **Validation:** check model identifiers and parameter compatibility against the catalog without making inference requests.
- **Comparison:** compare model details while separating incompatible pricing units or commercial terms.
- **Data quality:** source references, verification dates, confidence, catalog health and issue reporting.

Almanac serves metadata. It does not run inference, proxy provider APIs, or require model-provider API keys to serve its local catalog.

## Quick start

### Docker

Run the published image, including its bundled catalog:

```bash
docker run --rm -p 8080:8080 ghcr.io/wihlarkop/almanac:latest
```

The image's catalog can differ from the latest source checkout.

### Query the API

```bash
# Server and catalog health
curl http://localhost:8080/api/v1/health
curl http://localhost:8080/api/v1/catalog/health

# Discover models by creator or capability
curl "http://localhost:8080/api/v1/models?provider=openai&limit=5"
curl "http://localhost:8080/api/v1/models?capability=vision&limit=5"
curl "http://localhost:8080/api/v1/models?decision=true&endpoint_family=decisions&limit=10"

# Search and compare
curl "http://localhost:8080/api/v1/search?q=claude&limit=5"
curl "http://localhost:8080/api/v1/compare?models=openai/gpt-4o,anthropic/claude-opus-4-7"

# Discover native Decision APIs
curl "http://localhost:8080/api/v1/models?decision=true&limit=10"

# Validate model parameters against catalog metadata
curl -X POST http://localhost:8080/api/v1/validate \
  -H "content-type: application/json" \
  -d '{"model":"gpt-4o","provider":"openai","parameters":{"temperature":0.7}}'

# Send a trace ID and inspect conditional response headers
curl -i -H "X-Request-Id: example-trace-1" http://localhost:8080/api/v1/models/openai/gpt-4o
```

### Interactive documentation

When the server is running:

| Reference | URL |
| --- | --- |
| Swagger UI | [localhost:8080/swagger-ui/](http://localhost:8080/swagger-ui/) |
| Scalar | [localhost:8080/scalar](http://localhost:8080/scalar) |
| OpenAPI JSON | [localhost:8080/openapi.json](http://localhost:8080/openapi.json) |

## API reference

All catalog endpoints are under `/api/v1`.

| Method | Path | Description |
| --- | --- | --- |
| GET | `/health` | Server health |
| GET | `/models` | Filter, sort and paginate models |
| GET | `/models/{provider}/{id}` | Retrieve a model |
| GET | `/providers` | List model creators |
| GET | `/providers/{id}` | Retrieve creator metadata |
| GET | `/aliases` | List aliases |
| GET | `/aliases/{alias}` | Resolve an alias |
| GET | `/search` | Search model metadata |
| GET | `/suggest` | Suggest canonical model identifiers |
| GET | `/compare` | Compare models and documented pricing |
| POST | `/validate` | Validate identifiers and parameters |
| GET | `/stats` | Catalog statistics |
| GET | `/catalog/health` | Catalog coverage and freshness |
| GET | `/catalog/issues` | Catalog quality issues |

The API also exposes `GET /` for landing metadata and, with the `metrics` Cargo feature enabled, `GET /metrics` for Prometheus metrics.

### Response format

Catalog API responses use an envelope:

```json
{
  "success": true,
  "message": "OK",
  "data": {},
  "meta": {
    "timestamp": "2026-12-17T00:00:00Z"
  },
  "error": null
}
```

Paginated endpoints include `limit`, `offset`, and `total_data` in `meta`. Model and search requests support a page size of up to 100. Error responses include a machine-readable `error.code`.

Request IDs, gzip compression, representation-specific conditional requests (ETag), optional response caching, and optional per-IP rate limiting are supported. See the [API contracts](docs/api-contracts.md) and generated OpenAPI document for details.

## Catalog

### Creator-first inclusion policy

In Almanac, a **provider is the original developer of a model**: a company, organization, or research laboratory. Both proprietary and open-weight models can qualify.

A platform is not a model creator simply because it hosts, resells, routes, distributes, self-hosts, or provides inference for somebody else's model. Companies that both develop models and host third-party models are included only for their own model families.

First-party model cards on public registries such as Hugging Face can be used as source evidence. Hosting or distribution does not establish model ownership.

### Native Decision APIs

Almanac distinguishes native structured judgment and discriminative endpoints from an LLM generating JSON, using tools, or answering a classification prompt.

Use `decision=true` or `endpoint_family=decisions` to discover models supporting native decisions. A model with multiple endpoint families keeps one canonical identity. Decision-specific billing is not treated as ordinary text-generation pricing.

Read the [Decision API contract](docs/contracts/w3-decision-api-and-web-compat.md) for schema and client compatibility details.

### Data integrity

The source of truth is the checked-in YAML catalog, validated against JSON Schema and application rules.

Unknown values are not assumed to be free, active, supported, or verified. Prices may depend on endpoint, modality, billing unit, tier, or other commercial terms. Catalog presence does not guarantee that a model is currently available through a live API.

## Scraper

Almanac includes a Rust scraper that discovers model metadata from public sources and produces evidence-backed review reports. Sources can include first-party model lists, structured documentation, release notes, and verified creator repositories.

| Registration status | Providers |
| --- | ---: |
| Custom scraper | 76 |
| Generic scraper | 2 |
| Unregistered | 12 |
| **Total** | **90** |

*Wave 3 snapshot. Registration does not imply successful live extraction. Live verification and adapter repairs are the focus of Wave 4.*

### Run a discovery report

From a source checkout, with appropriate permission to access the public sources:

```bash
cargo run --locked -p almanac-scraper -- \
  --root . \
  --provider openai \
  --report-json scraper-report.json \
  --review-json review-queue.json \
  --review-summary review-summary.md
```

Use `--provider all` for a sequential run across registered providers. To create isolated review-only candidates, use `--stage-dir` with a directory outside the catalog tree. Inspect staged runs with `--inspect-staging` and revalidate a specific run with `--validate-staging`.

Direct catalog writes using `--write` are disabled. Candidate changes need review and validation before incorporation into the trusted catalog. Missing or unsuccessful fetches must not replace trusted values with guesses.

The [Scraper workflow](https://github.com/wihlarkop/almanac/actions/workflows/scraper.yml) can be run manually and uploads run receipts and review reports. Recurring scraping and automatic catalog publication are not enabled by this documentation.

See the [provider coverage matrix](docs/audits/w3-provider-coverage-matrix.md) for individual adapter status and limitations.

## Development

Requires Rust 1.100.1 (workspace minimum: 1.100).

```bash
git clone https://github.com/wihlarkop/almanac.git
cd almanac
cp .env.example .env
cargo run --locked -p almanac-server
```

The API listens on port 8080 by default. The local catalog is loaded from YAML; no database is required.

```bash
# Optimized server
cargo run --release --locked -p almanac-server

# Optional Prometheus metrics
cargo run --locked -p almanac-server --features metrics
```

### Configuration

Copy [`.env.example`](.env.example) for the full set of supported settings.

| Variable | Default | Purpose |
| --- | --- | --- |
| `PORT` | `8080` | HTTP port |
| `DATA_DIR` | `.` | Catalog directory |
| `CACHE_BACKEND` | `none` | Response caching: none, memory or Redis |
| `CACHE_TTL_SECS` | `300` | Cache lifetime in seconds |
| `RATE_LIMIT_RPS` | unset | Optional per-IP request limit |
| `RATE_LIMIT_BACKEND` | `memory` | Memory or Redis rate limiting |
| `REDIS_URL` | unset | Optional Redis connection |
| `TRUST_PROXY_HEADERS` | unset | Enable only behind a trusted proxy |
| `RUST_LOG`, `LOG_FORMAT` | see example | Logging configuration |
| `CATALOG_INCLUDE_PROVIDERS`, `CATALOG_EXCLUDE_PROVIDERS` | unset | Scope exposed creators |
| `CATALOG_INCLUDE_MODELS`, `CATALOG_EXCLUDE_MODELS` | unset | Scope exposed model IDs |
| `CATALOG_SCOPE_FILE` | unset | YAML catalog scope |

For example, expose only models from OpenAI and Anthropic:

```bash
CATALOG_INCLUDE_PROVIDERS=openai,anthropic cargo run --locked -p almanac-server
```

See the [deployment guide](docs/deployment.md) for Docker, Docker Compose, Render, Fly.io, Railway, Google Cloud Run and source builds.

### Repository structure

```text
almanac/
├── models/              Model YAML files, organized by creator
├── providers/           Model creator metadata
├── aliases.yaml         Aliases and canonical model identifiers
├── schema/              JSON Schema contracts
├── server/              Rust / Axum REST API
├── scraper/             Source adapters, reconciliation and review staging
├── validator/           Catalog and registry validation
└── docs/                API contracts, audits and deployment documentation
```

## Contributing

Contributions to model coverage, source accuracy, scraper adapters, and the API are welcome.

For catalog contributions:

1. Verify the original model creator and use authoritative source references.
2. Add or update `models/<provider>/<model-id>.yaml`, preserving canonical identifiers.
3. Use explicit unknown values when pricing, capabilities, lifecycle dates or limits cannot be established.
4. Document any verified successor or replacement-absence reason where required.
5. Attach relevant sources and accurate verification dates.
6. Update aliases only when the mapping is defensible.
7. Follow [AGENTS.md](AGENTS.md), the [model schema](schema/model.schema.json), and existing review procedures.

After source review, the existing verification suite can be run with:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo run --locked -p almanac-validator
cargo run --locked -p almanac-validator -- --check-registry
cargo test --workspace --locked
cargo build --workspace --locked
```

## Project links

- [Roadmap](https://github.com/wihlarkop/almanac/issues/52) — development priorities and status.
- [Issues](https://github.com/wihlarkop/almanac/issues) — report incorrect metadata, missing model creators, or scraper bugs.

## License

[MIT](LICENSE).

# Wave 5 API contract audit

Base reviewed: `3df04eb4054183efa908b0119280b65d12cef4f2` (Wave 4.3 merge).

This audit records source/documentation alignment for BE-13. It is not a live deployment or production API verification.

| Surface | Registered route | Contract points documented | Compatibility disposition |
| --- | --- | --- | --- |
| Health and statistics | `/health`, `/catalog/health`, `/stats` | Health is dynamic; stats are catalog metadata; response envelope and freshness caveats | Additive clarification |
| Model catalog | `/models`, `/models/{provider}/{id}` | Filters, default/max pagination, sort, stable ties, pricing-state semantics, native decision filter | Invalid enum/number values become explicit 400 rather than silently falling through |
| Providers and aliases | `/providers`, `/providers/{id}`, `/aliases`, `/aliases/{alias}` | Creator attribution and canonical provider-qualified alias targets | Ambiguous unqualified identities fail closed |
| Search and suggestions | `/search`, `/suggest` | Query bounds, relevance ranking, limits, alias attribution, pagination | Ranking contract retained; malformed inputs return structured errors |
| Validation | `/validate` | Provider-qualified IDs, ambiguity, unknown vs unsupported metadata, negative result semantics | HTTP 422 remains a normal validation result with `success=true`, `data.valid=false` |
| Comparison | `/compare` | 2–5 qualified IDs, typed offers, date windows, and fail-closed cheapest values | No cross-unit or cross-currency comparison |
| Errors and methods | All routes | JSON error codes, 405 `Allow`, request IDs, body-size and timeout statuses | Error status semantics retained; non-JSON rejections normalized |
| Conditional GET | API GET routes | Representation-specific weak ETag; exact path/query and canonical body; weak/list/wildcard matching; bodyless 304 | Fixes catalog-wide validators that could incorrectly validate filtered or paginated responses |
| OpenAPI | `/openapi.json`, `/swagger-ui`, `/scalar` | Route schemas, parameters, response and error semantics | Generated OpenAPI remains the source for operation-level details |

## Breaking-change review

The intended changes are backward-compatible for valid requests and successful response payloads. Invalid filter values that previously fell through now return `400 BAD_REQUEST`; clients depending on silent fallback should correct their query. ETags change from catalog-wide validators to representation-specific weak validators; clients should treat them as opaque and send them only with the corresponding URI. Negative model validation remains HTTP 422 with the established envelope. No catalog record or provider data is changed.

## Evidence limits

This audit read the route registrations and handler source at the base SHA. Generated OpenAPI runtime output, local API behavior, build, tests, and production deployment were not executed before SOURCE GO. The source review process must verify the integrated exact HEAD.

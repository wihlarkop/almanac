# Wave 4.3 R10–R11 hotfix receipt

**PR:** #107 (`codex/wave4-3-integrated`, Draft)
**Reviewed input HEAD:** `985431f4608474ae899337514f8722eec4569431`
**Status:** source changes prepared; fresh exact-HEAD SOURCE REVIEW pending.

## R10 — Lifecycle contract synchronization

The hosted API tests and Docker smoke test at the reviewed input HEAD failed while the server loaded models with `replacement_absence.reason_code: no_documented_successor`. The server enum accepted only `provider_discontinued` and `no_direct_successor`.

- Added `ReplacementAbsenceReason::NoDocumentedSuccessor` in `server/src/catalog.rs`. Its existing `#[serde(rename_all = "snake_case")]` and `ToSchema` derive serialize `no_documented_successor` and include the variant in generated OpenAPI schemas.
- Updated the cross-repository compatibility contract to include the reason and explain its evidence meaning. `no_direct_successor` remains an explicit direct-successor mapping; `no_documented_successor` records that reviewed first-party sources name no canonical replacement.
- Workspace search confirms the schema and scraper validator already accept the reason. The validator's retirement-only rule remains scoped to `provider_discontinued` and `no_direct_successor`; the new reason is allowed for sourced deprecating/deprecated/retired records. Existing catalog lifecycle records were not changed.

## R11 — Deterministic offer billing identity

- Made `PricingOffer.billing_mode` the canonical offer-level field. `OfferKey` now reads this field directly and is stable regardless of component order. The comparison identity remains seller, role, route, operation, billing mode, `effective_from`, and `effective_until`.
- Catalog parsing stores a declared offer mode once at offer level. Reconciliation promotes observed pricing-dimension mode to the offer key, strips it from emitted component qualifiers, and keeps the existing date-window grouping.
- Legacy typed-offer deserialization promotes a single consistent component mode to offer level. It rejects multiple component modes or a component mode that conflicts with an explicit offer mode; it does not discard conflicts. Canonical validation rejects component-level modes that remain after parsing.
- `compare_offer_lists` validates each offer before matching. Invalid offers become `ConflictingOffer` results, retaining fail-closed behavior. Distinct sync/batch offers, conditional component qualifiers, and effective-date windows remain separate.
- Updated the comparator and consumer documentation to describe the complete offer identity.

## Files changed for R10–R11

- `server/src/catalog.rs`
- `scraper/src/catalog.rs`
- `scraper/src/pricing_contract.rs`
- `scraper/src/reconcile.rs`
- `docs/contracts/w3-decision-api-and-web-compat.md`
- `docs/audits/w43-lane-b-coverage.md`
- `docs/audits/w43-integrated-review-manifest.md`
- `docs/ROADMAP.md`
- `docs/audits/w43-r10-r11-repair.md`

## Verification and hosted status

The owner-provided hosted results for input HEAD `985431f4608474ae899337514f8722eec4569431` were: Validate #50254985635 formatting, strict Clippy, catalog validation (1,323 files), scraper registry, scraper tests (52), and server unit tests (30) passed; 80 server API tests failed during catalog load. Docker #50254985687 image build passed and smoke test failed. The load error was the unsupported lifecycle enum variant. These results predate this repair; the updated head's automatic CI has not been polled.

Permitted local non-compiling checks are recorded in the integrated manifest. Builds, application execution, validator, Clippy, tests, and Docker checks were not run locally; fresh SOURCE GO is pending. No new automated tests, fixtures, dependencies, or schema relaxations were added.

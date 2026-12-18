# Wave 4.3 Lane D coverage receipt

Base: `d784f1c7bb5829929492981b8a451c87a8a355d6`. Counts are inventory/candidate identities, not verified API availability, price completeness, or live scrape success. Baseline count is model YAMLs in each provider directory at base.

| Provider | Baseline YAMLs | W41 classification rows | W42 classification rows | W42 final candidates | W42 R08 candidates | Receipt model rows | W43-03 queue entries |
|---|---:|---:|---:|---:|---:|---:|---:|
| `allenai` | 3 | 25 | 25 | 52 | 52 | 59 | 0 |
| `arcee` | 3 | 21 | 21 | 26 | 26 | 36 | 0 |
| `baai` | 3 | 38 | 37 | 61 | 61 | 70 | 0 |
| `essentialai` | 2 | 1 | 1 | 1 | 1 | 3 | 0 |
| `internlm` | 3 | 98 | 89 | 109 | 109 | 135 | 0 |
| `jina` | 30 | 5 | 5 | 1 | 1 | 91 | 55 |
| `nomic` | 3 | 9 | 6 | 15 | 15 | 21 | 0 |
| `nousresearch` | 3 | 19 | 19 | 28 | 28 | 37 | 0 |
| `openbmb` | 3 | 30 | 21 | 28 | 28 | 44 | 0 |
| `poolside` | 4 | 7 | 6 | 6 | 6 | 13 | 0 |
| `primeintellect` | 3 | 5 | 5 | 4 | 4 | 8 | 0 |
| `sakana` | 2 | 5 | 5 | 9 | 9 | 11 | 0 |
| `sarvam` | 3 | 5 | 5 | 15 | 15 | 19 | 1 |
| `tii` | 2 | 43 | 41 | 46 | 46 | 58 | 0 |
| `voyageai` | 33 | 2 | 2 | 3 | 3 | 39 | 3 |

## W43-03 pricing and conflicts

The receipt maps 59 unique W42 review IDs: 30 `pricing_drift` and 29 Jina `context_window` conflicts. See the item rows for exact source URLs, checked date, price unit/tier or context value and resolution. ReaderLM v2 is receipt-only because it was not in the base catalog.

## Existing baseline records

Fifty-one baseline records without W41/W42 identity rows or W42 candidate-manifest records are explicitly listed in the reconciliation TSV as unchanged. Their baseline source URLs are preserved as provenance pointers; no current field-level freshness or pricing verification is claimed.

## Remaining candidate work

Unverified generated candidate YAMLs and unrelated draft field edits remain outside the curated commits. No build, test, validator, or provider scrape was run.

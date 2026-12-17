# Wave 4.3 Lane D coverage receipt

Base: `d784f1c7bb5829929492981b8a451c87a8a355d6` (local branch HEAD).
Source inputs: W4.1 candidate classification, W4.2 candidate classification, final W42 and R08 manifests, and W42 review queue. Counts are candidate identities/manifest operations, not verified model count, API availability, or scrape success.

| Provider | W41 rows | W42 classification rows | W42 final candidates | W42 R08 candidates | W43-03 queue entries |
|---|---:|---:|---:|---:|---:|
| `allenai` | 25 | 25 | 52 | 52 | 0 |
| `arcee` | 21 | 21 | 26 | 26 | 0 |
| `baai` | 38 | 37 | 61 | 61 | 0 |
| `essentialai` | 1 | 1 | 1 | 1 | 0 |
| `internlm` | 98 | 89 | 109 | 109 | 0 |
| `jina` | 5 | 5 | 1 | 1 | 55 |
| `nomic` | 9 | 6 | 15 | 15 | 0 |
| `nousresearch` | 19 | 19 | 28 | 28 | 0 |
| `openbmb` | 30 | 21 | 28 | 28 | 0 |
| `poolside` | 7 | 6 | 6 | 6 | 0 |
| `primeintellect` | 5 | 5 | 4 | 4 | 0 |
| `sakana` | 5 | 5 | 9 | 9 | 0 |
| `sarvam` | 5 | 5 | 15 | 15 | 1 |
| `tii` | 43 | 41 | 46 | 46 | 0 |
| `voyageai` | 2 | 2 | 3 | 3 | 3 |

## W43-03 pricing and conflict disposition

The reconciliation TSV maps 59 unique review IDs: 30 `pricing_drift` and 29 `conflict`. All 29 conflict records concern Jina context windows; exact values were resolved from the official Jina model API where the exact model appeared. ReaderLM v2 has no baseline catalog file and is excluded from the curated YAML commit.

Pricing evidence was checked on 2026-12-17. Jina direct API prices are USD per 1M prompt/input tokens: $0.05 for the listed models except v5 text nano and v5 omni nano at $0.02; embedding/reranker output is zero where the API specifies it. Sarvam 105B introductory Serverless rates are INR 10 input / 0.25 cached input / 25 output per 1M tokens through 2026-12-31. Voyage-4-Large is USD 0.12 per 1M input tokens after 200M free per account. Current Voyage pricing docs omit Voyage Code 3 and Rerank 2.5, so the exact model prices are typed unknown, not zero.

## Remaining candidate work

Generated candidate YAMLs and unrelated draft field edits remain in the Lane D worktree and are not part of the curated commit. Identity classifications and manifest receipts do not establish per-field metadata verification. No application build, tests, validator, or live provider scraping were run.

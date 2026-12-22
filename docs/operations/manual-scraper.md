# Manual scraper guide

The scraper is a maintainer tool. You run it by hand, read its reports, check every fact against the provider's own pages, and open a normal pull request. It never edits `models/`, `providers/` or `aliases.yaml`, never commits, never opens a pull request, and has no schedule.

For the full flag reference and internals, see [scraper/README.md](../../scraper/README.md).

## Before you run

- Run commands from the repository root, on a checkout you can leave untouched until the run is finished.
- Keep every output outside the repository. The examples use sibling directories such as `../almanac-reports` and `../almanac-staging`. The scraper refuses a staging directory that is inside, equal to, or a parent of `--root`. Report and cache files inside a clean checkout make it dirty, which makes a staging run stale.
- A run makes live requests to public provider pages. Respect each source's terms and do not repeat runs in a loop.

## Run discovery (dry run, the default)

One provider:

```bash
cargo run --locked -p almanac-scraper -- --provider anthropic --root . --report-json ../almanac-reports/scraper-report.json --review-json ../almanac-reports/review-queue.json --review-summary ../almanac-reports/review-summary.md
```

All registered providers:

```bash
cargo run --locked -p almanac-scraper -- --provider all --concurrency 6 --root . --report-json ../almanac-reports/scraper-report.json --review-json ../almanac-reports/review-queue.json --review-summary ../almanac-reports/review-summary.md
```

- `--provider` defaults to `all`. Provider IDs are listed in [scraper/providers.json](../../scraper/providers.json). Entries with `registration: none` have no adapter and are reported as `unregistered` without any request.
- `--concurrency` is the number of providers scraped at once. The default is 6 and values are clamped to 1 through 16. Requests to the same origin are still paced across providers.
- Each provider run is also bounded: at most 80 requests, 48 pages, link depth 3, 8 MiB per response, 15 seconds per request, 3 attempts per page and 120 seconds in total. Reaching a limit produces a `partial` or `not_run` outcome, not a silent success.
- Without the three report flags, results go to the terminal only. Existing report files at those paths are replaced.
- `--cache-dir ../almanac-scraper-cache` optionally keeps a bounded HTTP cache, so unchanged pages can be answered with a 304.
- Ctrl+C cancels the run. Reports are still written, with status `cancelled` and exit code 3.
- `--write` is rejected with exit code 2.

## Stage candidate files

Add `--stage-dir` when you want draft YAML for models the catalog does not have:

```bash
cargo run --locked -p almanac-scraper -- --provider anthropic --root . --stage-dir ../almanac-staging --run-id anthropic-review-01
```

`--run-id` is optional. The default is a UTC timestamp plus the process ID. A run ID cannot be used twice. The scraper refuses it, before any request, with exit code 2 if `.reports/<run_id>` exists, even after the run was discarded. It never overwrites reports from an earlier run.

| Path | Content |
| --- | --- |
| `../almanac-staging/run-<run_id>/models/<provider>/<model_id>.yaml` | Draft model files, in the same layout as the catalog |
| `../almanac-staging/run-<run_id>/candidate-manifest.json` | File hashes, sources, review entry IDs, and the catalog commit and digest the run was based on |
| `../almanac-staging/.reports/<run_id>/` | `scraper-report.json`, `review-queue.json` and `review-summary.md` |

The terminal prints both directories. The report also lists them in `staging_run_dir` and `staged_candidates`.

Staging only ever creates files for new models:

- A model that already exists in the catalog is never staged. Differences appear in the review queue, next to the protected catalog value.
- Candidates with conflicting sources, or from a provider that has no file in `providers/`, are not staged. They also appear only in the review queue.
- Unknown facts stay unknown. `last_verified` is `null`, because scraping is not verification.

A cancelled staging run is never eligible, even when Ctrl+C arrives after the drafts were validated. Its readiness is `not_eligible`, and `candidate-manifest.json` stays incomplete (`manifest_complete: false`) with the cancellation first in `failure_reasons`. Drafts written before the signal stay on disk and stay listed in the manifest. Validation that had not started is skipped. Once the final status has been decided, Ctrl+C no longer changes the result and the scraper only finishes writing its reports. To get eligible drafts, run staging again with a new run ID.

## Read the receipt

`scraper-report.json` has one overall `run_status`:

| `run_status` | Meaning |
| --- | --- |
| `no_change` | Every source finished cleanly, at least one returned models, and nothing differs from the catalog |
| `candidates` | Every source finished cleanly and there are new models, changes, conflicts or prices that could not be compared to review |
| `partial` | Some coverage was obtained, but at least one source did not finish cleanly |
| `no_discovery` | Pages loaded, but no models were extracted from any of them |
| `failed` | Nothing usable was obtained |
| `blocked` | Every source was refused by policy, for example a disallowed host, redirect or private address |
| `unsupported` | Every source is marked unsupported |
| `cancelled` | The run was interrupted |
| `not_run` | Nothing was fetched, for example for an unregistered provider |

A `partial` run can still contain candidates. Check `review_counts_by_category`, which counts the review queue entries of each kind.

Each item in `providers` has its own `disposition`, using `complete`, `partial`, `failed`, `blocked`, `no_discovery`, `unsupported`, `unverified`, `not_run`, `cancelled` or `unregistered`. In a run of all providers, always read these too. One provider can return `no_discovery` while the overall status is `no_change`. `complete` means the configured pages were read. It does not mean the provider's whole model list was covered, which is why `source_coverage` is always `unverified`.

Individual requests are under `multi_source_receipt.sources[].fetches[]`, with the URL, `status_code`, `attempts`, `outcome` and `retry_after_seconds`.

Staging runs also have a `readiness` value. `ready_for_human_review` means the drafts passed full catalog validation. `not_eligible` lists the reasons they did not qualify. `no_changes` means no files were staged, so also check the review queue for differences on existing models.

| Exit code | Meaning |
| --- | --- |
| 0 | Clean run |
| 2 | Invalid arguments |
| 3 | The run was cancelled at any point, or at least one provider was partial, failed, blocked, unsupported, unverified or not run. Requested reports are still written |
| 4 | Catalog loading, staging, validation or report writing failed |

## What 403, 429 and empty results mean

None of these is evidence that a model was retired, renamed or made free. Never change `status` or pricing because of them.

- **403:** the site refused the request. It is not retried, the fetch is recorded as `http_error` with status code 403, and a source with no other successful page is `failed`. Read the page in a browser instead. Do not work around access controls.
- **429:** the site is rate limiting. The scraper honours `Retry-After` within its time budget and makes at most 3 attempts. If it still fails, wait and run that provider alone later.
- **Empty (`no_discovery`):** the page loaded but the parser found no models. The page probably changed layout or needs JavaScript, so the adapter may need a fix.

## Review the candidates

1. Read `review-summary.md`. `review-queue.json` has the same entries with full evidence.
2. Resolve every `conflict` first, then `pricing_drift`, `lifecycle_changed`, `new_alias` and `new_provider`. No category is ever accepted automatically.
3. Open the source URL of each entry and confirm the fact on the provider's own page. Entries marked `unverified` were often found by simple text matching and may not be models at all.
4. Confirm that the provider created the model and does not only host it.
5. Before copying anything, check that the staged files are intact and still match your checkout:

```bash
cargo run --locked -p almanac-scraper -- --root . --inspect-staging ../almanac-staging
cargo run --locked -p almanac-scraper -- --root . --validate-staging ../almanac-staging/run-anthropic-review-01
```

`--inspect-staging` lists the runs. `--validate-staging` prints JSON and exits with 4 if the run is not eligible. That includes edited or missing staged files, a missing `.reports/<run_id>/scraper-report.json`, a report whose run ID or staged files differ from the manifest, a source that did not finish cleanly, a catalog that already has the model, or any change since the run to the commit, the catalog content, or a checkout that was clean and no longer is. For a stale run, stage again on the current checkout.

A cancelled run has an incomplete manifest. `--inspect-staging` lists it with `incomplete: true`. `--validate-staging` stops before the JSON output, prints the recorded reasons including the cancellation, and exits with 4.

A run that was killed before it wrote its report has no evidence and is never eligible. Its report directory stays empty and its run ID stays used. Runs staged by a scraper version that did not record `staged_candidates` in the report must be staged again.

This command checks staged files only. Its `run_status` can be `no_change` when the original report says `candidates`, because differences on existing models are never staged.

Drafts from a run that is not eligible are still on disk. Treat them as research notes and verify every field yourself.

## Turn candidates into a pull request

1. Create a branch from an up to date `main`:

   ```bash
   git switch -c catalog/anthropic-new-models
   ```

2. Copy only the files you accepted. `-n` keeps `cp` from overwriting an existing record:

   ```bash
   cp -n ../almanac-staging/run-anthropic-review-01/models/anthropic/<model_id>.yaml models/anthropic/
   ```

   Do not copy `candidate-manifest.json`, `.almanac-staging-run.json` or the reports.

3. Edit each file. Fill in what you confirmed and leave the rest unknown. Set `last_verified` to the date you checked the sources, and set `confidence: official` only when an official provider page in `sources` supports the record.
4. Apply changes to existing models, aliases and providers by hand in their current files, using the review queue as a checklist.
5. Run the catalog validator:

   ```bash
   cargo run --locked -p almanac-validator
   ```

   Add `-- --check-urls` to also check that source URLs are reachable. That makes network requests.

6. Review the diff, commit, push and open the pull request as usual. List the source URLs and the date you checked them.
7. When you no longer need the run, remove it:

   ```bash
   cargo run --locked -p almanac-scraper -- --root . --discard-staging ../almanac-staging/run-anthropic-review-01
   ```

   This removes the run directory only. The reports in `.reports/<run_id>` are kept, and the run ID stays used.

## Run it from GitHub Actions

The [Scraper workflow](../../.github/workflows/scraper.yml) runs only when a maintainer starts it. In the Actions tab choose **Scraper**, then **Run workflow**, and select a provider and concurrency. The same with the GitHub CLI:

```bash
gh workflow run scraper.yml -f provider=anthropic -f concurrency=6
gh run download <run-id> -n scraper-receipts-<run-id>
```

It performs a dry run with read-only repository permissions and uploads one artifact, `scraper-receipts-<run-id>`, with `scraper-output.txt`, `scraper-report.json`, `review-queue.json` and `review-summary.md`. The job page shows the start of the summary. The job fails when the scraper exits with a non-zero code, including for partial coverage, and the artifact is still uploaded.

The workflow does not stage YAML. To get draft files, run the scraper locally with `--stage-dir`.

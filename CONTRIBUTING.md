# Contributing to Almanac

Almanac is maintained by hand through normal GitHub pull requests. Maintainers and community contributors follow the same process: find a primary source, edit YAML, validate, open a PR, get it reviewed. Nothing is published or merged automatically.

The schemas in [`schema/`](schema/) and the validator are the authority on what is accepted. These guides explain how to fill them in honestly.

## Pick your task

| Task | Guide |
| --- | --- |
| Add a model creator (`providers/<id>.yaml`) | [Model creators](docs/contributing/providers.md) |
| Add or update a model, alias, lifecycle or Decision API metadata | [Models and aliases](docs/contributing/models.md) |
| Record unknown values, prices and sources | [Unknown values, pricing and provenance](docs/contributing/pricing-and-provenance.md) |
| Look for changes with the scraper | [Manual scraper](docs/operations/manual-scraper.md) |

The scraper is optional. It is a dry run tool that discovers candidates for a person to review. Its output is not verified data, and it never publishes anything. Check every value against the source before you copy it into the catalog.

## Ground rules

1. `provider` means the organization that developed the model, not a host, reseller, gateway or marketplace.
2. Every changed fact needs a primary source URL and the date you checked it.
3. Unknown is not zero, free, `false`, `active` or verified. Say it is unknown.
4. Keep one PR to one coherent change, such as one provider or one model family.

## Validate locally

You need the Rust toolchain used by [the Validate workflow](.github/workflows/validate.yml). From the repository root, the fastest check for catalog edits is:

```bash
cargo run -p almanac-validator
```

It checks provider, model and alias files against the schemas and the cross file rules, and checks that the scraper registry is in sync. Errors fail the run. Warnings do not, but read them. Add `--check-urls` to also test that source URLs respond (needs network access, reports warnings only, and does not prove that a page supports your claim).

CI runs these on every pull request, plus a dependency audit:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p almanac-validator
cargo test
cargo build -p almanac-server
```

## Open a pull request

1. Fork (or, for maintainers, clone) the repository and create a branch from current `main`, for example `catalog/add-jev-1-16`. Do not commit to `main`.
2. Make the change and validate it.
3. Commit with a short conventional message, for example `feat(catalog): add TypeSafe Jev 1.16.0`.
4. Push the branch and open a PR against `main`. In the description, state what changed, list each source URL with the date you checked it, and say what you left unknown and why. If you could not run validation, say so.

## What reviewers check

* The provider is the model's creator, with evidence that names the model family.
* Each value is supported by the linked source for that exact model version and route.
* Unknown values are marked as unknown, with no filled in defaults.
* Prices keep their unit, currency, denominator, seller and conditions.
* Lifecycle changes, replacements and alias retargets have their own evidence.
* Existing data is not removed or renamed without an explanation and a compatibility plan.
* CI passes. A passing run shows the files are consistent, not that the facts are true.

Automated coding agents working in this repository must also follow [AGENTS.md](AGENTS.md).

## Reporting a problem instead

If you cannot open a PR, [open an issue](https://github.com/wihlarkop/almanac/issues) with the model or provider ID, what is wrong, and a source URL.

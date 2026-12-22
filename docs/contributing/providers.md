# Adding a model creator

[Back to CONTRIBUTING.md](../../CONTRIBUTING.md)

## Eligibility

A provider is the company, research lab or organization that developed the model. It does not matter where the model runs.

| Case | Eligible |
| --- | --- |
| Creator offers its own model by API, as open weights or both | Yes |
| Cloud company that also develops models | Only for the models it developed |
| Host, reseller, gateway, aggregator or marketplace of other organizations' models | No |
| Hosted fine tune, quantization or wrapper without evidence of independent authorship | No |

Embedding, reranking, speech, image, video, 3D and typed decision models all qualify. See [AGENTS.md section 1A](../../AGENTS.md) for the policy and the [creator eligibility audit](../audits/be16-creator-eligibility.md) for how earlier providers were assessed. The audit leaves many existing providers as `AMBIGUOUS_REVIEW`, so an existing entry is not a precedent for weaker evidence.

## Evidence to put in the PR

* An official model card, release note or API model list that names the model family and attributes its development to the organization. A homepage is not enough.
* The official website and, if there is one, API documentation.
* The family and version you are adding, and whether it is offered by API, as open weights or both.

If ownership is unclear, open an issue instead of adding the provider.

## Provider file

Create `providers/<id>.yaml`. The [provider schema](../../schema/provider.schema.json) allows exactly these fields:

| Field | Required | Notes |
| --- | --- | --- |
| `id` | Yes | Matches `^[a-z][a-z0-9_-]*$`, equals the file name, and names the directory under `models/` |
| `display_name` | Yes | |
| `website` | Yes | `http` or `https` URL |
| `api_docs` | No | `http` or `https` URL |

```yaml
id: typesafe
display_name: TypeSafe AI
website: https://typesafe.ai
api_docs: https://api.typesafe.ai/docs
```

Add at least one [model](models.md) in `models/<id>/` in the same PR. The domains of `website` and `api_docs` matter: a model with `confidence: official` must cite a source on one of them.

## Update the scraper registry

`scraper/providers.json` lists every provider, and validation fails when it is stale. After adding a provider or changing its `display_name` or `api_docs`, regenerate it and commit the result:

```bash
cargo run -p almanac-validator -- --write-registry
```

Do not edit that file by hand. A new provider is listed as unregistered and unverified, which is expected. Adding a scraper adapter is separate, optional work. `cargo run -p almanac-validator -- --check-registry` checks only providers and the registry.

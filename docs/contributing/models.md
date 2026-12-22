# Adding or updating models and aliases

[Back to CONTRIBUTING.md](../../CONTRIBUTING.md)

The [model schema](../../schema/model.schema.json) is the full reference. It rejects fields it does not define. Read [unknown values, pricing and provenance](pricing-and-provenance.md) before filling in values.

## File location and naming

* Path: `models/<provider>/<id>.yaml`.
* `id` equals the file name, matches `^[a-z0-9][a-z0-9._-]*$`, and is unique across all providers.
* `provider` equals the directory name and an `id` in `providers/`.
* One model is one file, even when it serves several API surfaces.
* Booleans are `true` or `false`.

Keep existing IDs. Renaming or deleting a model breaks API clients, so retire it through `status` instead. Deprecated, retired and legacy models belong in the catalog with accurate status.

## Required fields

All of these keys must be present. Some accept `null` with a matching state field.

| Field | Value |
| --- | --- |
| `id`, `provider`, `display_name` | Strings |
| `status` | `unknown`, `active`, `deprecating`, `deprecated`, `retired` |
| `context_window`, `max_output_tokens` | Integer of at least 1, or `null` |
| `modalities` | `input`: `text`, `image`, `audio`, `video`, `file`. `output`: `text`, `image`, `audio`, `video`, `embedding`, `music`, `3d`, `decision`. Or `null` |
| `capabilities` | Map of name to boolean. Reuse names already in the catalog |
| `parameters` | Lists `supported`, `rejected`, `deprecated_for_this_model`. A parameter may appear in only one |
| `last_verified` | `YYYY-MM-DD` or `null` |
| `confidence` | `official`, `inferred`, `community`, `unknown` |
| `endpoint_family` | `unknown`, `chat_completions`, `responses`, `custom`, `agent`, `search`, `embeddings`, `reranking`, `image_generation`, `speech`, `transcription`, `video_generation`, `realtime`, `ocr`, `music_generation`, `mesh_generation`, `decisions` |
| `sources` | At least one `{ url, last_verified }`. Only `url` is required |

## Optional fields

`release_date`, `deprecation_date`, `sunset_date`, `replacement`, `replacement_absence`, `context_window_state`, `max_output_tokens_state`, `modalities_state`, `capabilities_state`, `parameters_state`, `pricing`, `pricing_state`, `pricing_offers`, `unpriced_reason`, `supported_endpoint_families`, `decision_api`.

For a complete example, copy the shape (not the values) of [gpt-6-luna.yaml](../../models/openai/gpt-6-luna.yaml).

## Updating a model

Change only the facts you checked. Set `last_verified` on the sources you actually reviewed, and set the model `last_verified` only when you reviewed the entry against its sources. Running a scraper or a validator is not verification.

## Lifecycle and replacement

| Status | Use when the creator's sources show |
| --- | --- |
| `active` | The model is currently offered |
| `deprecating` | A deprecation has been announced and is not yet in effect |
| `deprecated` | The model is deprecated but not yet shut down |
| `retired` | The model is no longer served |
| `unknown` | Lifecycle is not established |

A missing page, a 403 or a failed scrape is not evidence of deprecation or retirement. A host ending its own endpoint does not by itself retire the creator's model, so state that scope if you record it.

Dates must be in order: `release_date`, then `deprecation_date`, then `sunset_date`.

A `deprecating`, `deprecated` or `retired` model needs one of these:

* `replacement`: the `id` of an existing model that the source names or maps as successor. Do not pick a newer model on your own.
* `replacement: null` plus `replacement_absence`, with `reason_code`, `summary` (at least 10 characters), `sources` (at least one) and optionally `effective_date`.

| `reason_code` | Meaning |
| --- | --- |
| `no_documented_successor` | The reviewed first party sources name no replacement |
| `no_direct_successor` | Retired models only. The lifecycle mapping states there is no direct successor |
| `provider_discontinued` | Retired models only, and the provider has no `active` or `deprecating` model |

## Aliases

[`aliases.yaml`](../../aliases.yaml) maps a name developers type to a canonical model `id`, under the `aliases:` key.

```yaml
aliases:
  gpt-4o-latest: gpt-4o
```

The validator requires that:

* the target is an existing model `id` and is not `retired`;
* the target is not itself an alias (no chains);
* the alias is not also a model `id`, and appears only once;
* an alias ending in `-latest` points to an `active` model.

Retargeting an alias changes behavior for API clients. Cite evidence that the name now refers to the new model (for example the creator's alias table or migration notice). A newer release is not enough.

## Native Decision API models

Use this only for a first party decision or discriminative endpoint, or a native decision model. A general LLM asked for JSON, structured output or tool calls does not qualify.

* Set `endpoint_family: decisions`, or add `decisions` to `supported_endpoint_families` when the model also serves generative endpoints.
* Add `decision_api` with `native: true`. The two settings above require it, and it requires one of them.
* Optional `decision_api` fields: `native_name`, `endpoints`, `availability` (`hosted_api`, `open_weight`, `hosted_and_open_weight`, `preview`, `deprecated`, `retired`, `unavailable`, `unknown`), `primitives` (`noul`, `predicate`, `boolean`, `choice`, `score`, `box`, `locate`, `span`, `number`, `rubric`, `probability`, `confidence`), `supported_input_modalities` (`text`, `json`, `image`, `audio`, `video`, `file`), `max_questions_per_request`, `context_window`, `probabilities_supported`, `confidence_semantics`, `base_model_lineage`, `notes`, `sources`.
* Do not copy limits or prices from a generative endpoint to the decision endpoint without a source. Decision prices go in `pricing_offers` with their own `route` and `modality: decision`.

See the [Decision API contract](../contracts/w3-decision-api-and-web-compat.md) and examples [jev-1.16.0.yaml](../../models/typesafe/jev-1.16.0.yaml) (decision only) and [gpt-6-luna.yaml](../../models/openai/gpt-6-luna.yaml) (both).

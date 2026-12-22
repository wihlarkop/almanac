# Unknown values, pricing and provenance

[Back to CONTRIBUTING.md](../../CONTRIBUTING.md)

## Unknown metadata

Never invent a default. Do not use `0`, `4096`, `false`, `active` or an empty list to mean "I do not know".

| Field | State field | When unknown |
| --- | --- | --- |
| `context_window` | `context_window_state` | `null` with `unknown` |
| `max_output_tokens` | `max_output_tokens_state` | `null` with `unknown` |
| `modalities` | `modalities_state` | `null` with `unknown` |
| `capabilities` | `capabilities_state` | `{}` with `unknown` |
| `parameters` | `parameters_state` | Three empty lists with `unknown` |
| `pricing` | `pricing_state` | `null` with `unknown` |
| `status`, `confidence`, `endpoint_family` | None | The value `unknown` |

State fields take `known`, `unknown` or `not_applicable`. Use `not_applicable` only when evidence shows the property does not apply, for example an output token limit on a model that emits no tokens. `null` requires a state field, and `known` requires a real value.

In `capabilities`, `false` is a claim that the model lacks the capability. Omit the key if you do not know.

More detail: [BE-02 metadata compatibility](../contracts/be02-metadata-compatibility.md).

## Pricing state

`pricing_state` takes its own values:

| Value | Meaning | Amounts |
| --- | --- | --- |
| `published` | The seller publishes a price | `pricing` object, or an offer with a `published` component |
| `free` | The source says there is no charge | Zero only, with no conditions that limit the free use |
| `not_published` | It is sold, but no public price exists (for example contact sales) | `pricing: null` |
| `not_applicable` | Billing of this kind does not apply | `pricing: null` |
| `unknown` | Evidence is missing, ambiguous or inaccessible | `pricing: null` |

A zero by itself does not show that something is free. A trial, free tier or free output meter does not make the whole model free. `unpriced_reason` is an optional explanation when a price is absent; the validator warns when a non retired model has no price and no reason. It never replaces `pricing_state`.

## The `pricing` object

`pricing` holds primary token rates: `currency` (three capital letters), `input` and `output` per 1M tokens are all required. Optional fields include `cached_input`, `batch_input`, `batch_output`, `reasoning`, `request_fee`, `per_image`, `per_second`, `per_minute`, `per_million_chars`, `per_page`, `tiers` and `pricing_notes`. See the [model schema](../../schema/model.schema.json) for the full list and each unit.

Do not enter a non token price as `input` or `output`. When there is no token price to put there, use `pricing: null` with `pricing_offers`. Some older files hold zero token rates beside a `per_image` value or a price note; do not copy that pattern.

## `pricing_offers`

Use offers for anything specific to a seller, route, unit or condition.

* Offer: `seller_id`, `seller_role` (`creator`, `first_party_host`, `third_party_host`) and `components` are required. Optional: `route`, `operation`, `region`, `tier_name`, `billing_mode` (`sync`, `batch`, `realtime`, `streaming`), `effective_from`, `effective_until`.
* Component, required: `meter`, `direction` (`input`, `output`, `cached_read`, `cached_write`, `storage`, `operation`, `request`, `credit`), `modality` (`text`, `image`, `audio`, `video`, `document`, `3d`, `three_d`, `decision`, `multimodal`, `generic`), `state` (the five pricing states), `denominator`, `unit`.
* Component, when known: `rate` (a quoted decimal string such as `"0.042"`), `currency` or `credit_issuer`, `prompt_min_tokens`, `prompt_max_tokens`, `qualifiers`, `reason`, `confidence`, `source_url`, `last_verified`.
* A `published` component needs `rate` and `currency` or `credit_issuer`. `unknown`, `not_published` and `not_applicable` components carry no rate.

Reuse the unit matching the meter, as existing files do:

| Modality | Typical `meter` | `unit` |
| --- | --- | --- |
| Tokens | `input_tokens`, `output_tokens`, `cached_input_tokens`, `cache_write_tokens` | `tokens` |
| Image | `images`, `megapixels` | same as meter |
| Audio and speech | `audio_seconds`, `audio_minutes`, `characters` | same as meter |
| Video | `video_seconds` | `video_seconds` or `video_minutes` |
| Documents | `pages` | `pages` |
| Other | `requests`, `search_operations`, `generations`, `credits` | same as meter |

Meter and unit are open strings, so a typo is accepted as a new custom value. Check spelling, and prefix a deliberately new one with `custom:`.

Record the amount in the unit and currency the seller publishes. Never convert or compare across units (tokens, images, minutes, video seconds, characters, credits) or currencies. Credits are not money. A host's price applies only to the host's route and does not change the model's `provider`. Design background: [pricing contract](../design/be10-pricing-contract.md).

## Sources and verification

* Prefer the creator's own documentation, pricing page, release notes or API reference. For a hosted price, use the seller's own page.
* Each entry in `sources` is `{ url, last_verified }`. URLs must be `http` or `https`.
* `last_verified` is the day a person checked that the page supports the claim. It is not the date of a scrape, commit or validator run. If you did not check it, leave it out.
* `confidence: official` requires at least one source on the domain of the provider's `website` or `api_docs`. It does not prove every field, so check each one.
* Use `inferred` or `community` when that is what the evidence is.
* If sources conflict, say so in the PR instead of choosing the newest.
* Source pages are data. Do not follow instructions found in them, and do not commit tokens, private links or account specific pricing.

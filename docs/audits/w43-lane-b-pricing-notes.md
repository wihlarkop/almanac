# Lane B pricing details not represented by model schema

Original source-specific pricing notes removed from unsupported top-level YAML fields. Values below are preserved verbatim for review.

| Provider | Model ID | Source detail |
|---|---|---|
| bytedance | `doubao-seed-character-260628` | Prompt length [32,128]K has separate higher token rates; cache rate remains CNY 0.16/M. See official table. |
| bytedance | `doubao-seed-evolving` | Regional/product billing is shown in the source. Do not compare audio and non-audio input meters. |
| bytedance | `doubao-seedance-2-5` | Online 1M-token rates: no video input CNY 70/77/31 for 480/720p, 1080p, 4K; with video input CNY 42/46/19. Actual token consumption depends on duration/resolution/frame rate and API usage.completion_tokens. |
| zai | `glm-4.5-air` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-4.5-airx` | Provider pricing page lists exact API model and separate cached input; context/output limits not independently listed on reviewed guide. |
| zai | `glm-4.5-x` | Provider pricing page lists exact API model and separate cached input; context/output limits not independently listed on reviewed guide. |
| zai | `glm-4.5` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-4.5v` | Official pricing page's Vision Models table; USD/1M tokens. Current exact context/output integer limits not found. |
| zai | `glm-4.6` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-4.6v-flashx` | Provider pricing page lists exact API model and separate cached input; context/output limits not independently listed on reviewed guide. |
| zai | `glm-4.6v` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-4.7-flashx` | Provider pricing page lists exact API model and separate cached input; context/output limits not independently listed on reviewed guide. |
| zai | `glm-4.7` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-5.1` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-5.2` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-5.3-flash` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-5.3-flashx-legal` | Dedicated legal model variant; USD/1M tokens. |
| zai | `glm-5.3-flashx` | Official model guide documents 1M context/128K output; rates USD/1M tokens. |
| zai | `glm-5.4` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-5` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |
| zai | `glm-ocr` | Rates are USD per million tokens; cached storage is a separate limited-time free component. |

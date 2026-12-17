# Wave 3 Provider & Scraper Coverage Matrix (`w3-provider-coverage-matrix`)

> Updated: **2026-12-17** (Wave 3 `W3-07`).
> **Total cataloged providers covered:** **86** (**62** baseline providers + **24** W3-07 new verified creators).
> **Sibling `w3-decisions` scope (not in W3-07 writable tree):** `typesafe`, `liquid` (`VERIFIED_CREATOR`), `cloudflare` (`AMBIGUOUS_REVIEW`), `respan` (`HOST_ONLY_EXCLUDED`).
> **Verification discipline (`AGENTS.md` Sections 0C, 2, 2B):**
> - No live network scraping was executed (`LIVE_SCRAPE_VERIFIED`: `NOT RUN`).
> - No `cargo build`/`check`/`clippy`/`test`/`run` was executed before exact-HEAD SOURCE GO (`CATALOG_VALIDATED` at runtime: `NOT RUN — SOURCE REVIEW PENDING`).
> - Statuses below distinguish static registration, source accessibility, and gap disposition honestly.

## Summary Breakdown

| Cohort / Scope | Count | Registration / Coverage State |
| --- | ---: | --- |
| Baseline — Custom spiders (`CUSTOM_PROVIDER_IDS`) | 24 | Registered in `scraper/src/registry.rs` (`anthropic`, `google`, `mistral`, `cartesia` also have Scraper v2 proof adapters) |
| Baseline — Generic spiders (`SIMPLE_PROVIDERS`) | 30 | Registered via `DocPageSpider` in `scraper/src/registry.rs` |
| Baseline — Previously missing registrations | 8 | `haiper`, `hidream`, `kling`, `pika`, `reve`, `suno`, `synthesia`, `udio` — `UNREGISTERED` / `UNSUPPORTED` or `BLOCKED` |
| W3-07 New Creators — HF JSON API spiders created | 20 | `scraper/src/spiders/<slug>.rs` created in W3-07; pending integrator wiring in `spiders/mod.rs` & `registry.rs` |
| W3-07 New Creators — No clean unauthenticated list endpoint | 4 | `hume`, `sensetime`, `iflytek`, `cognition` — `UNSUPPORTED` or `BLOCKED` without auth/JS docs |
| **Total** | **86** | **62 baseline + 24 W3-07** |

### Status Key
- `SOURCE_VERIFIED`: Official public model-card, API docs, or release URL verified via web search for creator & flagship entries; live spider fetch not run.
- `DISCOVERED`: Registered static/API spider URL exists in codebase; extraction accuracy & live fetch unverified.
- `CATALOG_VALIDATED`: Schema/catalog YAML exists and passes static inspection (`validator` CLI run is `NOT RUN — SOURCE REVIEW PENDING` under Section 0C).
- `UNSUPPORTED`: Provider lacks an unauthenticated, structured public model-list endpoint (e.g. consumer-only, enterprise-only, or interactive JS/OpenAPI portal without model catalog JSON).
- `BLOCKED`: Official docs/API endpoint requires account authentication, console login, or regional/anti-bot gating.
- `DISCONTINUED`: Provider or model line retired/discontinued.

---

## 1. Baseline 62 Providers (24 Custom + 30 Generic + 8 Missing)

| Provider ID | Baseline Cohort | Registration | Adapter / Spider | Primary Source URL | Status | Gaps / Notes |
| --- | --- | --- | --- | --- | --- | --- |
| `adobe` | BE-09 | generic | `DocPageSpider` | `https://developer.adobe.com/firefly-api/docs/guides/models/` | `DISCOVERED` | HTML `<code>` heuristic unverified; BE-16 `AMBIGUOUS_REVIEW` |
| `ai21` | BE-07 | generic | `DocPageSpider` | `https://docs.ai21.com/docs/overview` | `DISCOVERED` | Mintlify docs; model-list endpoint not verified |
| `alibaba` | BE-06 | custom | `spiders/alibaba.rs` | `https://www.alibabacloud.com/help/en/model-studio/getting-started/models` | `DISCOVERED` | Mixed creator/host (`BE-16`); retain Qwen/Wan only |
| `amazon` | BE-06 | generic | `DocPageSpider` | `https://docs.aws.amazon.com/bedrock/latest/userguide/models-supported.html` | `DISCOVERED` | Mixed creator/host (`BE-16`); Bedrock page includes 3rd-party models |
| `anthropic` | BE-05 | custom + v2 | `spiders/anthropic.rs` + `AnthropicDocsAdapter` | `https://platform.claude.com/docs/en/docs/about-claude/models/all-models` | `DISCOVERED` | Multi-source proof adapter wired; live fetch not run |
| `assemblyai` | BE-08 | generic | `DocPageSpider` | `https://www.assemblyai.com/docs/models` | `DISCOVERED` | Static docs heuristic unverified |
| `baidu` | BE-06 | generic | `DocPageSpider` | `https://qianfan.cloud.baidu.com/doc/WENXINWORKSHOP/s/Nlks5zkzu` | `DISCOVERED` | Mixed creator/host (`BE-16`); retain ERNIE only |
| `bfl` | BE-09 | generic | `DocPageSpider` | `https://docs.bfl.ml/` | `DISCOVERED` | Static docs heuristic unverified |
| `bytedance` | BE-06 | custom | `spiders/bytedance.rs` | `https://www.volcengine.com/docs/82379/1382513` | `DISCOVERED` | Mixed creator/host (`BE-16`); retain Doubao/Seed only |
| `cartesia` | BE-08 | custom + v2 | `spiders/cartesia.rs` + `ChangelogFeedAdapter` | `https://docs.cartesia.ai/build-with-cartesia/tts-models/api-changes` | `DISCOVERED` | Multi-source proof adapter wired; live fetch not run |
| `cohere` | BE-05 | custom | `spiders/cohere.rs` | `https://docs.cohere.com/v2/docs/models` | `DISCOVERED` | Filters deployment prefixes; live fetch not run |
| `deepgram` | BE-08 | custom | `spiders/deepgram.rs` | `https://developers.deepgram.com/docs/models-languages-overview` | `DISCOVERED` | Multi-page HTML/pricing spider; live fetch not run |
| `deepseek` | BE-05 | custom | `spiders/deepseek.rs` | `https://api-docs.deepseek.com/quick_start/pricing` | `DISCOVERED` | Unfiltered shared `extract_model_ids`; needs verification |
| `elevenlabs` | BE-08 | custom | `spiders/elevenlabs.rs` | `https://elevenlabs.io/docs/models` | `DISCOVERED` | Custom HTML spider; live fetch not run |
| `google` | BE-05 | custom + v2 | `spiders/google.rs` + `GoogleGeminiDocsAdapter` | `https://ai.google.dev/gemini-api/docs/models` | `DISCOVERED` | Mixed creator/host (`BE-16`); proof adapter wired |
| `haiper` | BE-09 | **none (missing)** | none | `https://haiper.ai/api` | `UNSUPPORTED` | Previously missing registration; no verified public unauthenticated model-list API or structured catalog page |
| `heygen` | BE-09 | custom | `spiders/heygen.rs` | `https://docs.heygen.com/reference/list-voices-v2` | `DISCOVERED` | Voice list ref rather than model catalog; live fetch not run |
| `hidream` | BE-09 | **none (missing)** | none | `https://github.com/HiDream-ai/HiDream-I1` | `UNSUPPORTED` | Previously missing registration; GitHub repo lead only, no structured API model list (BE-16 `AMBIGUOUS_REVIEW`) |
| `ibm` | BE-07 | generic | `DocPageSpider` | `https://www.ibm.com/docs/en/watsonx/saas?topic=solutions-supported-foundation-models` | `DISCOVERED` | Mixed creator/host (`BE-16`); retain Granite only |
| `ideogram` | BE-09 | custom | `spiders/ideogram.rs` | `https://developer.ideogram.ai/api-reference/api-reference/generate` | `DISCOVERED` | Custom HTML spider; live fetch not run |
| `inception` | BE-07 | custom | `spiders/inception.rs` | `https://docs.inceptionlabs.ai/` | `DISCOVERED` | Filters `mercury-*`; live fetch not run |
| `inflection` | BE-07 | generic | `DocPageSpider` | `https://developers.inflection.ai/docs/introduction` | `DISCOVERED` | Mintlify docs; BE-16 `AMBIGUOUS_REVIEW` |
| `inworld` | BE-08 | generic | `DocPageSpider` | `https://docs.inworld.ai/docs/tutorial-text/v2/` | `DISCOVERED` | Static docs heuristic unverified |
| `jina` | BE-07 | generic | `DocPageSpider` | `https://jina.ai/models/` | `DISCOVERED` | Static docs heuristic unverified |
| `kling` | BE-09 | **none (missing)** | none | `https://klingai.com/global/dev/docs` | `BLOCKED` | Previously missing registration; developer portal requires auth/regional session and lacks public JSON model list |
| `leonardo` | BE-09 | custom | `spiders/leonardo.rs` | `https://docs.leonardo.ai/` | `DISCOVERED` | Custom HTML spider; live fetch not run |
| `lightricks` | BE-09 | generic | `DocPageSpider` | `https://docs.ltx.video/` | `DISCOVERED` | Static docs heuristic unverified |
| `lmnt` | BE-08 | generic | `DocPageSpider` | `https://docs.lmnt.com/` | `DISCOVERED` | Static docs heuristic unverified |
| `luma` | BE-09 | custom | `spiders/luma.rs` | `https://docs.lumalabs.ai/` | `DISCOVERED` | Filters `ray-*`, `photon-*`, `dream-machine*` |
| `meshy` | BE-09 | generic | `DocPageSpider` | `https://docs.meshy.ai/` | `DISCOVERED` | Static docs heuristic unverified |
| `meta` | BE-06 | custom | `spiders/meta.rs` | `https://www.llama.com/docs/model-cards-and-prompt-formats/llama3_1/` | `DISCOVERED` | Custom HTML spider; live fetch not run |
| `microsoft` | BE-06 | custom | `spiders/microsoft.rs` | `https://learn.microsoft.com/en-us/azure/ai-services/openai/concepts/models` | `DISCOVERED` | Mixed creator/host (`BE-16`); retain Phi/MAI/TRELLIS only |
| `minimax` | BE-07 | generic | `DocPageSpider` | `https://platform.minimaxi.com/document/model-introduction` | `DISCOVERED` | Static docs heuristic unverified |
| `mistral` | BE-05 | custom + v2 | `spiders/mistral.rs` + `MistralDocsAdapter` | `https://docs.mistral.ai/getting-started/models/models_overview/` | `DISCOVERED` | Multi-source proof adapter wired; live fetch not run |
| `moonshot` | BE-07 | custom | `spiders/moonshot.rs` | `https://platform.kimi.ai/docs/models` | `DISCOVERED` | Custom HTML/JSON extractor; live fetch not run |
| `naver` | BE-07 | generic | `DocPageSpider` | `https://clovastudio.stream.naver.com/docs` | `DISCOVERED` | Regional portal; JS rendering risk |
| `nomic` | BE-07 | generic | `DocPageSpider` | `https://docs.nomic.ai/reference/endpoints/nomic-embed-text` | `DISCOVERED` | Static docs heuristic unverified |
| `nvidia` | BE-06 | generic | `DocPageSpider` | `https://docs.nvidia.com/nim/large-language-models/latest/supported-models.html` | `DISCOVERED` | Mixed creator/host (`BE-16`); NIM catalog lists 3rd-party models |
| `openai` | BE-05 | custom | `spiders/openai.rs` | `https://platform.openai.com/docs/models` | `DISCOVERED` | Platform docs often CF/JS gated; live fetch not run |
| `perplexity` | BE-07 | custom | `spiders/perplexity.rs` | `https://docs.perplexity.ai/guides/model-cards` | `DISCOVERED` | BE-16 `AMBIGUOUS_REVIEW` on upstream lineage |
| `pika` | BE-09 | **none (missing)** | none | `https://pika.art/api` | `UNSUPPORTED` | Previously missing registration; consumer/product API portal without public unauthenticated model-list spec |
| `pixverse` | BE-09 | generic | `DocPageSpider` | `https://docs.pixverse.ai/` | `DISCOVERED` | Static docs heuristic unverified |
| `playht` | BE-08 | generic | `DocPageSpider` | `https://docs.play.ai/documentation/rest-api` | `DISCOVERED` | Mintlify docs heuristic unverified |
| `recraft` | BE-09 | generic | `DocPageSpider` | `https://www.recraft.ai/docs` | `DISCOVERED` | Static docs heuristic unverified |
| `reka` | BE-07 | generic | `DocPageSpider` | `https://docs.reka.ai/` | `DISCOVERED` | Static docs heuristic unverified |
| `reve` | BE-09 | **none (missing)** | none | `https://replicate.com/reve-image` | `UNSUPPORTED` | Previously missing registration; declared URL is Replicate host page, not first-party model API |
| `runway` | BE-09 | generic | `DocPageSpider` | `https://docs.runwayml.com/` | `DISCOVERED` | Static docs heuristic unverified |
| `stabilityai` | BE-09 | generic | `DocPageSpider` | `https://platform.stability.ai/docs/api-reference` | `DISCOVERED` | Static docs heuristic unverified |
| `stepfun` | BE-07 | generic | `DocPageSpider` | `https://platform.stepfun.com/docs/overview/concept` | `DISCOVERED` | Static docs heuristic unverified |
| `suno` | BE-08 | **none (missing)** | none | `https://docs.suno.com` | `UNSUPPORTED` | Previously missing registration; no verified public official API model-list endpoint |
| `synthesia` | BE-09 | **none (missing)** | none | `https://docs.synthesia.io` | `UNSUPPORTED` | Previously missing registration; enterprise video API without public model-list endpoint |
| `tencent` | BE-06 | generic | `DocPageSpider` | `https://cloud.tencent.com/document/product/1729/104753` | `DISCOVERED` | Mixed creator/host (`BE-16`); retain Hunyuan only |
| `tripo` | BE-09 | generic | `DocPageSpider` | `https://platform.tripo3d.ai/docs` | `DISCOVERED` | Static docs heuristic unverified |
| `udio` | BE-08 | **none (missing)** | none | `https://udio.com/api` | `UNSUPPORTED` | Previously missing registration; consumer product/API landing without public model-list endpoint |
| `upstage` | BE-07 | generic | `DocPageSpider` | `https://developers.upstage.ai/docs/apis/model-overview` | `DISCOVERED` | Mintlify docs heuristic unverified |
| `vidu` | BE-09 | generic | `DocPageSpider` | `https://platform.vidu.studio/docs` | `DISCOVERED` | Static docs heuristic unverified |
| `voyageai` | BE-07 | custom | `spiders/voyageai.rs` | `https://docs.voyageai.com/docs/embeddings` | `DISCOVERED` | Multi-page HTML/JSON extractor; live fetch not run |
| `writer` | BE-07 | generic | `DocPageSpider` | `https://dev.writer.com/api-guides/models` | `DISCOVERED` | Static docs heuristic unverified |
| `xai` | BE-05 | custom | `spiders/xai.rs` | `https://docs.x.ai/docs/models` | `DISCOVERED` | Custom HTML spider; live fetch not run |
| `xiaomi` | BE-07 | custom | `spiders/xiaomi.rs` | `https://huggingface.co/MiMo-AI` | `DISCOVERED` | Filters `mimo-*` on Hugging Face |
| `yi` | BE-07 | generic | `DocPageSpider` | `https://platform.lingyiwanwu.com/docs` | `DISCOVERED` | Static docs heuristic unverified |
| `zai` | BE-07 | custom | `spiders/zai.rs` | `https://docs.z.ai/` | `DISCOVERED` | Filters `glm-*`; live fetch not run |

---

## 2. W3-07 New Verified Creators (24)

| Provider ID | Spider File (`scraper/src/spiders/`) | Registration State | Primary Source URL | Filter / Scope | Status | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| `allenai` | `allenai.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=allenai&limit=100` | `allenai/` + `olmo-`, `molmo` | `SOURCE_VERIFIED` | Open-weight LLMs & VLMs; pricing `not_published` |
| `arcee` | `arcee.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=arcee-ai&limit=100` | `arcee-ai/` + `afm-`, `trinity-`, `virtuoso-`, `caller`, `maestro` | `SOURCE_VERIFIED` | Open-weight foundation & MoE models |
| `nousresearch` | `nousresearch.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=NousResearch&limit=100` | `NousResearch/` + `hermes-` | `SOURCE_VERIFIED` | Hermes 3 & 4 series; excludes non-Hermes forks |
| `sakana` | `sakana.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=SakanaAI&limit=100` | `SakanaAI/` + `evollm-`, `tinyswallow-`, `taid-` | `SOURCE_VERIFIED` | Open-weight JP/TAID models |
| `zyphra` | `zyphra.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=Zyphra&limit=100` | `Zyphra/` + `zamba`, `zonos` | `SOURCE_VERIFIED` | Hybrid SSM LLMs + Zonos TTS |
| `primeintellect` | `primeintellect.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=PrimeIntellect&limit=100` | `PrimeIntellect/` + `intellect-` | `SOURCE_VERIFIED` | INTELLECT 1/2/3 open-weight series |
| `essentialai` | `essentialai.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=EssentialAI&limit=100` | `EssentialAI/` + `rnj-` | `SOURCE_VERIFIED` | `rnj-1` and `rnj-1.5` instruct models |
| `huggingface` | `huggingface.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=HuggingFaceTB&limit=100` (+ `HuggingFaceH4`, `HuggingFaceM4`) | Strict org prefix (`HuggingFaceTB/`, `HuggingFaceH4/`, `HuggingFaceM4/`) + `smollm`, `smolvlm`, `idefics`, `zephyr` | `SOURCE_VERIFIED` | Never ingests third-party Hub models |
| `inclusionai` | `inclusionai.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=inclusionAI&limit=100` | `inclusionAI/` + `ling-`, `ring-` | `SOURCE_VERIFIED` | Ant Group InclusionAI MoE series |
| `meituan` | `meituan.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=meituan-longcat&limit=100` | `meituan-longcat/` + `longcat-` | `SOURCE_VERIFIED` | LongCat Flash family |
| `internlm` | `internlm.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=internlm&limit=100` (+ `OpenGVLab`) | `internlm/` (`internlm`), `OpenGVLab/` (`internvl`) | `SOURCE_VERIFIED` | Shanghai AI Lab LLM + VLM families |
| `openbmb` | `openbmb.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=openbmb&limit=100` | `openbmb/` + `minicpm` | `SOURCE_VERIFIED` | MiniCPM4, MiniCPM-o, MiniCPM-V |
| `tii` | `tii.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=tiiuae&limit=100` | `tiiuae/` + `falcon` | `SOURCE_VERIFIED` | Falcon3 & Falcon-H1 series |
| `lgai` | `lgai.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=LGAI-EXAONE&limit=100` | `LGAI-EXAONE/` + `exaone-` | `SOURCE_VERIFIED` | EXAONE 3.5 & 4.0 series |
| `kyutai` | `kyutai.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=kyutai&limit=100` | `kyutai/` + `stt-`, `hibiki-`, `moshi` | `SOURCE_VERIFIED` | Streaming STT & simultaneous speech translation |
| `hume` | none | Unregistered (`UNSUPPORTED`) | `https://dev.hume.ai` | N/A | `SOURCE_VERIFIED` / `UNSUPPORTED` | Official docs verified (`hume-evi-3`, `octave-tts-2`); interactive docs lack unauthenticated static model JSON |
| `sarvam` | `sarvam.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=sarvamai&limit=100` | `sarvamai/` + `sarvam-` | `SOURCE_VERIFIED` | HF spider discovers `sarvam-m` (`deprecated`); `sarvam-105b` & `bulbul-v3` verified on `docs.sarvam.ai` |
| `kakao` | `kakao.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=kakaocorp&limit=100` | `kakaocorp/` + `kanana-` | `SOURCE_VERIFIED` | Kanana 1.5 dense, MoE, and VLM |
| `fishaudio` | `fishaudio.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=fishaudio&limit=100` | `fishaudio/` + `fish-speech`, `openaudio-`, `s2-`, `drama-` | `SOURCE_VERIFIED` | Open-weight TTS & S2-Pro; hosted API uses UTF-8 byte billing |
| `baai` | `baai.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=BAAI&limit=100` | `BAAI/` + `bge-`, `emu` | `SOURCE_VERIFIED` | Embeddings (`bge-m3`), reranker (`bge-reranker-v2-m3`), multimodal (`emu3-chat`) |
| `sensetime` | none | Unregistered (`BLOCKED` / `UNSUPPORTED`) | `https://platform.sensenova.cn/docs` | N/A | `SOURCE_VERIFIED` / `BLOCKED` | SenseNova V6 API docs live on regional portal; `sensenova` HF org holds partial open weights only |
| `iflytek` | none | Unregistered (`BLOCKED`) | `https://www.xfyun.cn/doc/spark/Web.html` | N/A | `SOURCE_VERIFIED` / `BLOCKED` | Spark model tiers verified in docs; console/account authentication required for API discovery |
| `cognition` | none | Unregistered (`UNSUPPORTED`) | `https://docs.devin.ai` | N/A | `SOURCE_VERIFIED` / `UNSUPPORTED` | `swe-grep` & `swe-grep-mini` are proprietary internal subagent models without a public model-list endpoint |
| `poolside` | `poolside.rs` | Pending `mod.rs`/`registry.rs` wiring | `https://huggingface.co/api/models?author=poolside&limit=100` | `poolside/` + `laguna-` | `SOURCE_VERIFIED` | HF spider covers open-weight `Laguna`; `Malibu`/`Point` remain enterprise/Bedrock proprietary |

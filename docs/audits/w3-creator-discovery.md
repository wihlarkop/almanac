# Wave 3 Creator Discovery & Eligibility Audit (`w3-creator-discovery`)

> Audit date: **2026-12-17**. Scope: Wave 3 (`W3-07`) creator-eligibility screening under `AGENTS.md` Section 1A, extending [BE-16 creator eligibility](be16-creator-eligibility.md).
> **Policy:** `provider` denotes the company, research lab, or organization that authored/developed a first-party model family — never merely an inference hosting vendor, model marketplace, routing gateway, aggregator, or cloud reseller.

## Summary counts (Wave 3 additions & candidate/host screening)

| Classification | Count | Notes |
| --- | ---: | --- |
| `VERIFIED_CREATOR` (W3-07 onboarded) | 24 | New `providers/<slug>.yaml` + flagship `models/<slug>/*.yaml` added in W3-07 |
| `VERIFIED_CREATOR` (`w3-decisions` onboarded) | 4 | `typesafe`, `liquid`, `cloudflare` (`@cf/cloudflare/clef*` only), `respan` (`Span 01`/`01 Lite`/`02` open-weight Decision models only) — see mixed-host exclusions below |
| `CANDIDATE` | 1 | `kwaipilot` — verified first-party coding model weights; queued pending Kuaishou consolidation review |
| `AMBIGUOUS_REVIEW` | 1 | `cursor` (RL post-train on Moonshot `Kimi K2.5`) |
| `HOST_ONLY_EXCLUDED` | 7 | `cerebras`, `together`, `fireworks`, `openrouter`, `replicate`, `groq`, `fal` (plus third-party hosted routes on `cloudflare` Workers AI and `respan` gateway) |

> **Baseline preservation:** All 62 baseline providers retain their BE-16 classifications in [be16-creator-eligibility.md](be16-creator-eligibility.md); the nine mixed first-party/host clouds (`alibaba`, `amazon`, `baidu`, `bytedance`, `google`, `ibm`, `microsoft`, `nvidia`, `tencent`) remain eligible solely for their internally authored model families.

---

## 1. `VERIFIED_CREATOR` — W3-07 Onboarded First-Party Creators (24)

| Provider ID | Organization | Flagship families onboarded | Primary first-party evidence / HF org | Authorship & boundary notes |
| --- | --- | --- | --- | --- |
| `allenai` | Allen Institute for AI (Ai2) | OLMo 2 (`olmo-2-32b-instruct`, `olmo-2-13b-instruct`), Molmo 2 (`molmo2-8b`) | [allenai.org](https://allenai.org), [huggingface.co/allenai](https://huggingface.co/allenai) | First-party open-weight LLM and vision-language models. |
| `arcee` | Arcee AI | AFM (`afm-4.5b`), Trinity (`trinity-mini`, `trinity-large-thinking`) | [arcee.ai](https://www.arcee.ai), [huggingface.co/arcee-ai](https://huggingface.co/arcee-ai) | Pretrained `afmoe`/AFM architectures authored by Arcee AI. |
| `nousresearch` | Nous Research | Hermes 3 & Hermes 4 (`hermes-4-70b`, `hermes-4-405b`, `hermes-3-llama-3.1-70b`) | [nousresearch.com](https://nousresearch.com), [huggingface.co/NousResearch](https://huggingface.co/NousResearch) | First-party Hermes instruction/reasoning releases; excludes unrelated community uploads. |
| `sakana` | Sakana AI | EvoLLM-JP (`evollm-jp-v1-7b`), TinySwallow (`tinyswallow-1.5b-instruct`) | [sakana.ai](https://sakana.ai), [huggingface.co/SakanaAI](https://huggingface.co/SakanaAI) | Evolutionary model-merging and TAID distillation families authored by Sakana AI. |
| `zyphra` | Zyphra | Zamba2 (`zamba2-7b-instruct`, `zamba2-2.7b-instruct`), Zonos (`zonos-v0.1-hybrid`) | [zyphra.com](https://www.zyphra.com), [huggingface.co/Zyphra](https://huggingface.co/Zyphra) | Hybrid SSM/Transformer LLMs and Zonos TTS models authored by Zyphra. |
| `primeintellect` | Prime Intellect | INTELLECT (`intellect-1-instruct`, `intellect-2`, `intellect-3`) | [primeintellect.ai](https://www.primeintellect.ai), [huggingface.co/PrimeIntellect](https://huggingface.co/PrimeIntellect) | Distributed RL/pretraining model series authored by Prime Intellect. |
| `essentialai` | Essential AI | rnj-1 (`rnj-1-instruct`, `rnj-1.5-instruct`) | [essential.ai](https://www.essential.ai), [huggingface.co/EssentialAI](https://huggingface.co/EssentialAI) | First-party `rnj-1` / `rnj-1.5` foundation models. |
| `huggingface` | Hugging Face | SmolLM3 (`smollm3-3b`), SmolVLM2 (`smolvlm2-2.2b-instruct`), Idefics3 (`idefics3-8b-llama3`), Zephyr (`zephyr-7b-beta`) | [huggingface.co](https://huggingface.co), [huggingface.co/HuggingFaceTB](https://huggingface.co/HuggingFaceTB) | **Strict boundary:** admits only first-party `HuggingFaceTB`, `HuggingFaceH4`, and `HuggingFaceM4` releases; third-party Hub models are strictly excluded. |
| `inclusionai` | InclusionAI (Ant Group) | Ling (`ling-mini-2.0`, `ling-lite-1.5`), Ring (`ring-lite`) | [huggingface.co/inclusionAI](https://huggingface.co/inclusionAI) | Open-weight MoE chat and reasoning models under Ant Group's InclusionAI org. |
| `meituan` | Meituan | LongCat Flash (`longcat-flash-chat`, `longcat-flash-thinking`, `longcat-flash-lite`) | [longcat.chat](https://longcat.chat), [huggingface.co/meituan-longcat](https://huggingface.co/meituan-longcat) | First-party LongCat MoE models authored by Meituan. |
| `internlm` | InternLM (Shanghai AI Lab) | InternLM3 (`internlm3-8b-instruct`), InternVL3 (`internvl3-8b`, `internvl3-78b`) | [internlm.intern-ai.org.cn](https://internlm.intern-ai.org.cn), [huggingface.co/internlm](https://huggingface.co/internlm) | Shanghai AI Lab language (`internlm/`) and vision-language (`OpenGVLab/`) releases. |
| `openbmb` | OpenBMB | MiniCPM4 (`minicpm4-8b`), MiniCPM-o (`minicpm-o-2.6`), MiniCPM-V (`minicpm-v-4`) | [openbmb.cn](https://www.openbmb.cn), [huggingface.co/openbmb](https://huggingface.co/openbmb) | First-party MiniCPM text, vision, and omni models. |
| `tii` | Technology Innovation Institute | Falcon3 (`falcon3-10b-instruct`), Falcon-H1 (`falcon-h1-34b-instruct`) | [tii.ae](https://www.tii.ae), [huggingface.co/tiiuae](https://huggingface.co/tiiuae) | First-party Falcon open-weight models developed by TII. |
| `lgai` | LG AI Research | EXAONE 3.5 & 4.0 (`exaone-3.5-32b-instruct`, `exaone-4.0-32b`) | [lgresearch.ai](https://www.lgresearch.ai), [huggingface.co/LGAI-EXAONE](https://huggingface.co/LGAI-EXAONE) | First-party EXAONE bilingual/reasoning foundation models. |
| `kyutai` | Kyutai | Kyutai STT (`stt-1b-en-fr`, `stt-2.6b-en`), Hibiki (`hibiki-2b`) | [kyutai.org](https://kyutai.org), [huggingface.co/kyutai](https://huggingface.co/kyutai) | First-party open-weight streaming speech-to-text and simultaneous speech translation models. |
| `hume` | Hume AI | EVI 3 (`hume-evi-3`), Octave 2 (`octave-tts-2`) | [hume.ai](https://www.hume.ai), [dev.hume.ai](https://dev.hume.ai) | Proprietary speech-language models (`HUME_AI` provider in Hume API). |
| `sarvam` | Sarvam AI | Sarvam 105B (`sarvam-105b`), Sarvam-M (`sarvam-m`, deprecated), Bulbul v3 (`bulbul-v3`) | [sarvam.ai](https://www.sarvam.ai), [docs.sarvam.ai](https://docs.sarvam.ai) | First-party Indic LLM and speech models; `sarvam-m` marked `deprecated` with replacement `sarvam-105b`. |
| `kakao` | Kakao | Kanana 1.5 (`kanana-1.5-8b-instruct-2505`, `kanana-1.5-15.7b-a3b-base`, `kanana-1.5-v-3b-instruct`) | [kakaocorp.com](https://www.kakaocorp.com), [huggingface.co/kakaocorp](https://huggingface.co/kakaocorp) | First-party Kanana dense, MoE, and vision-language models. |
| `fishaudio` | Fish Audio | Fish Speech 1.5 (`fish-speech-1.5`), S2-Pro (`s2-pro`), OpenAudio S1-Mini (`openaudio-s1-mini`) | [fish.audio](https://fish.audio), [docs.fish.audio](https://docs.fish.audio) | First-party speech synthesis models (both open-weight and hosted API). |
| `baai` | BAAI | BGE-M3 (`bge-m3`), BGE Reranker v2 M3 (`bge-reranker-v2-m3`), Emu3 (`emu3-chat`) | [baai.ac.cn](https://www.baai.ac.cn), [huggingface.co/BAAI](https://huggingface.co/BAAI) | First-party embedding, reranking, and multimodal models. |
| `sensetime` | SenseTime | SenseNova V6 (`sensenova-v6-pro`, `sensenova-v6-turbo`), SenseNova Loop (`sensenova-loop-9b`) | [sensetime.com](https://www.sensetime.com), [platform.sensenova.cn/docs](https://platform.sensenova.cn/docs) | First-party SenseNova proprietary API and open-weight models. |
| `iflytek` | iFLYTEK | Spark (`spark-4.0-ultra`, `spark-pro-128k`, `spark-lite`) | [iflytek.com](https://www.iflytek.com), [xfyun.cn/doc/spark/Web.html](https://www.xfyun.cn/doc/spark/Web.html) | First-party Spark language models on iFLYTEK Open Platform. |
| `cognition` | Cognition AI | SWE-grep (`swe-grep`, `swe-grep-mini`) | [cognition.ai](https://cognition.ai), [docs.devin.ai](https://docs.devin.ai) | Proprietary RL-trained agentic code-retrieval models bundled inside Devin and Windsurf Fast Context. |
| `poolside` | Poolside | Laguna (`laguna-m.1`, `laguna-s-2.1`), Malibu (`malibu`), Point (`point`) | [poolside.ai](https://poolside.ai), [docs.poolside.ai](https://docs.poolside.ai) | First-party proprietary (`Malibu`/`Point`) and open-weight (`Laguna`) software-engineering models. |

---

## 2. `VERIFIED_CREATOR` — `w3-decisions` Decision API Creators (4)

| Candidate ID | Organization | Families | Primary evidence | Authorship & mixed-host boundary notes |
| --- | --- | --- | --- | --- |
| `typesafe` | TypeSafe AI | Jev (`System One` typed probabilistic decision models) | [typesafe.ai/blog/introducing-system-one-models-and-jev](https://typesafe.ai/blog/introducing-system-one-models-and-jev), [api.typesafe.ai/docs](https://api.typesafe.ai/docs) | Verified first-party non-chat creator per BE-16/BE-17. |
| `liquid` | Liquid AI | LFM2 + `d1` / `d1.1` / `d1.2` native decision models | [liquid.ai](https://www.liquid.ai), [huggingface.co/LiquidAI](https://huggingface.co/LiquidAI) | Verified first-party hybrid conv/attention and native decision model creator. |
| `cloudflare` | Cloudflare | Clef (`@cf/cloudflare/clef`, `clef-flash`, `clef-omni`, `clef-2`) | [developers.cloudflare.com/workers-ai/models](https://developers.cloudflare.com/workers-ai/models/) | **Mixed creator/host boundary:** Eligible strictly for Cloudflare's first-party Clef Decision models (`@cf/cloudflare/clef*`); third-party models hosted on Workers AI (`@cf/meta/...`, `@cf/qwen/...`, etc.) and AI Gateway routes remain strictly excluded. |
| `respan` | Respan AI | Span (`span-01`, `span-01-lite`, `span-02`) | [respan.ai](https://respan.ai), [huggingface.co/respanai](https://huggingface.co/respanai) | **Mixed creator/host boundary:** Eligible strictly for Respan's published open-weight native Decision models (`huggingface.co/respanai`); Respan's third-party LLM routing/observability gateway remains strictly excluded as an inference host. |

---

## 3. `CANDIDATE` — Queued for Future Onboarding

| Candidate ID | Organization | Observed models | Primary evidence | Rationale & remaining check |
| --- | --- | --- | --- | --- |
| `kwaipilot` | Kuaishou / KwaiKAT | `Kwaipilot/KAT-Coder-V2.5-Dev`, `kat-coder-pro-v2.5` | [huggingface.co/Kwaipilot/KAT-Coder-V2.5-Dev](https://huggingface.co/Kwaipilot/KAT-Coder-V2.5-Dev) | Verifiable first-party agentic coding models (262,144 context window, July 2026 technical report). Held as `CANDIDATE` pending decision on whether to onboard under `kwaipilot` vs consolidate with existing Kuaishou video provider `kling`. |

---

## 4. `AMBIGUOUS_REVIEW` — Post-Trained / Scope-Pending Entities (1)

| Entity | Classification | Observed surface | Evidence | Rationale & required resolution |
| --- | --- | --- | --- | --- |
| `cursor` | `AMBIGUOUS_REVIEW` | Cursor Composer (`kimi-k2p5-rl-0317-s515-fast`) | [cursor.com/blog/composer](https://cursor.com/blog/composer) | Cursor (Anysphere) trains specialized RL/CPT coding models inside the Cursor IDE, but observed model IDs (`kimi-k2p5-rl-...`) reflect post-training over Moonshot AI's `Kimi K2.5` open-weight model without standalone model-card/API publication. Hold for review per `AGENTS.md` Section 1A before admitting as a distinct creator. |

---

## 5. `HOST_ONLY_EXCLUDED` — Inference Providers, Gateways, Marketplaces & Routers

The following entities **must NOT** be added as canonical `provider` creators in `providers/*.yaml` or `models/<provider>/*.yaml`. If distribution routing is modeled in a future wave, they belong exclusively in non-authoritative serving/offer metadata (`seller_role: third_party_host`).

| Entity | Role | Primary evidence | Exclusion rationale |
| --- | --- | --- | --- |
| `cerebras` | Inference hardware cloud | [cerebras.ai](https://www.cerebras.ai) | Serves ultra-fast inference for third-party creators (Meta Llama, Qwen, Cognition `swe-grep`, etc.), not an original model-family creator. |
| `together` | Inference & fine-tuning cloud | [together.ai](https://www.together.ai) | Primarily an inference/hosting platform for third-party open-weight models; host catalog entries cannot create canonical models. |
| `fireworks` | Serverless inference platform | [fireworks.ai](https://fireworks.ai) | Hosts and accelerates third-party open-weight models; not a canonical first-party creator. |
| `openrouter` | Multi-provider LLM router & marketplace | [openrouter.ai](https://openrouter.ai) | Unified routing gateway aggregating first- and third-party APIs; explicitly prohibited as a model creator under Section 1A. |
| `replicate` | Cloud model hosting marketplace | [replicate.com](https://replicate.com) | Hosts community and third-party model deployments (already flagged on baseline `reve`); not a creator. |
| `groq` | LPU inference cloud | [groq.com](https://groq.com) | Serves third-party models (Llama, Gemma, Whisper, etc.) on LPU hardware; inference host only. |
| `fal` | Generative media inference host | [fal.ai](https://fal.ai) | Hosts third-party image/video/audio models (FLUX, Kling, Wan, etc.); distribution host only. |

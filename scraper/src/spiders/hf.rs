use std::collections::HashSet;

use anyhow::Result;

use crate::model::ScrapedModel;

/// Extract first-party Hugging Face model slugs matching `org_prefixes` and `model_prefixes`.
pub fn extract_hf_models(
    body: &str,
    provider: &str,
    org_prefixes: &[&str],
    model_prefixes: &[&str],
) -> Result<Vec<ScrapedModel>> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(body)?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    for entry in entries {
        let Some(raw_id) = entry["id"].as_str().or_else(|| entry["modelId"].as_str()) else {
            continue;
        };
        let Some(slug_raw) = org_prefixes.iter().find_map(|p| raw_id.strip_prefix(p)) else {
            continue;
        };
        let normalized = slug_raw.to_ascii_lowercase();
        if !model_prefixes.iter().any(|p| normalized.starts_with(p))
            || is_quant_or_packaging_variant(&normalized)
            || !is_valid_model_slug(&normalized)
        {
            continue;
        }
        if seen.insert(normalized.clone()) {
            models.push(ScrapedModel {
                id: normalized,
                provider: provider.into(),
                source_url: format!("https://huggingface.co/{raw_id}"),
                ..Default::default()
            });
        }
    }

    Ok(models)
}

fn is_quant_or_packaging_variant(id: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "-gguf",
        "-awq",
        "-gptq",
        "-exl2",
        "-mlx",
        "-mlx-4bit",
        "-mlx-6bit",
        "-mlx-8bit",
        "-mlx-bf16",
        "-mlx-fp16",
        "-fp8",
        "-fp8-block",
        "-fp8-dynamic",
        "-fp4",
        "-nvfp4",
        "-mxfp4",
        "-bf16",
        "-fp16",
        "-fp32",
        "-int4",
        "-int8",
        "-2bit",
        "-3bit",
        "-4bit",
        "-8bit",
        "-w4a4",
        "-w4a16",
        "-w8a8",
        "-bnb-4bit",
        "-bnb-8bit",
        "-dflash",
        "-eagle",
        "-lora",
        "-loras",
        "-tokenizer",
        "-onnx",
        "-coreml",
        "-tflite",
        "-openvino",
        "-tensorrt",
        "-mlc",
        "-api_doc",
        "-llama-format",
    ];
    if SUFFIXES.iter().any(|suffix| id.ends_with(suffix)) {
        return true;
    }
    const INFIXES: &[&str] = &[
        "-gguf-",
        "-awq-",
        "-gptq-",
        "-exl2-",
        "-mlx-",
        "-rs-q",
        "-rs-bf16",
        "-rs-fp16",
        "-pytorch-",
        "-q4f32",
        "-q4f16",
        "-step-",
        "_stage",
        "-stage-",
        "-bnb-",
    ];
    INFIXES.iter().any(|infix| id.contains(infix))
}

fn is_valid_model_slug(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

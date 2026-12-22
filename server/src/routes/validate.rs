use crate::{
    catalog::{Model, ModelStatus},
    error::ApiError,
    fuzzy,
    request::RequestContext,
    response::ApiResponse,
    state::{AppState, CatalogSnapshot},
};
use axum::{
    Extension,
    extract::rejection::JsonRejection,
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ValidateRequest {
    /// Canonical id, provider-qualified id (provider/model-id) or alias
    pub model: String,
    /// Expected model creator; required to disambiguate an id shared by several creators
    pub provider: Option<String>,
    #[schema(value_type = Object)]
    pub parameters: Option<HashMap<String, serde_json::Value>>,
    pub modalities: Option<ValidateModalities>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ValidateModalities {
    pub input: Option<Vec<String>>,
    pub output: Option<Vec<String>>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ValidateResponse {
    /// True when there are no errors; warnings do not affect validity
    pub valid: bool,
    /// Unqualified canonical model id, or null when no single model was resolved
    pub canonical_id: Option<String>,
    pub errors: Vec<ValidationIssue>,
    pub warnings: Vec<ValidationIssue>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ValidationIssue {
    pub code: String,
    pub message: String,
    pub suggestions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/validate",
    tag = "Validation",
    operation_id = "validate_model",
    summary = "Validate model",
    description = "Checks a model id or alias, provider, parameters and modalities against catalog metadata. No inference request is made. A completed negative result is HTTP 422 with success=true and data.valid=false; malformed requests are HTTP 400. Unknown metadata produces warnings, not confirmed compatibility.",
    request_body = ValidateRequest,
    responses(
        crate::response::SharedTransportErrorResponses,
        (
            status = 200,
            description = "Validation passed (data.valid=true); data.warnings may be non-empty",
            body = ApiResponse<ValidateResponse>,
            examples(
                ("valid" = (
                    summary = "Known model",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "valid": true,
                            "canonical_id": "gpt-4o",
                            "errors": [],
                            "warnings": []
                        },
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        ),
        (
            status = 400,
            description = "Invalid JSON body or unsupported media type",
            body = ApiResponse<crate::response::EmptyData>,
            examples(
                ("error" = (
                    summary = "Bad request",
                    value = json!({
                        "success": false,
                        "message": "Failed to parse the request body as JSON: missing field `model`",
                        "data": null,
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": { "code": "BAD_REQUEST" }
                    })
                ))
            )
        ),
        (
            status = 422,
            description = "Request processed but data.valid=false; a business result using a success envelope (success=true, error=null)",
            body = ApiResponse<ValidateResponse>,
            examples(
                ("invalid" = (
                    summary = "Unknown model",
                    value = json!({
                        "success": true,
                        "message": "OK",
                        "data": {
                            "valid": false,
                            "canonical_id": null,
                            "errors": [
                                {
                                    "code": "MODEL_NOT_FOUND",
                                    "message": "'gpt-99' is not a known model id or alias",
                                    "suggestions": ["gpt-4o", "gpt-4o-mini"]
                                }
                            ],
                            "warnings": []
                        },
                        "meta": { "timestamp": "2026-05-03T00:00:00Z" },
                        "error": null
                    })
                ))
            )
        )
    )
)]
pub async fn validate(
    Extension(state): Extension<Arc<CatalogSnapshot>>,
    Extension(context): Extension<RequestContext>,
    payload: Result<Json<ValidateRequest>, JsonRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Json(req) = match payload {
        Ok(payload) => payload,
        Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return Ok((
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(ApiResponse::error(
                    "request body too large",
                    "PAYLOAD_TOO_LARGE",
                )),
            )
                .into_response());
        }
        Err(error) => {
            return Err(ApiError::BadRequest {
                message: error.body_text(),
            });
        }
    };
    let state = state.state.as_ref();

    let mut errors: Vec<ValidationIssue> = Vec::new();
    let mut warnings: Vec<ValidationIssue> = Vec::new();

    let (model, lookup_issue) = resolve_model(state, &req.model, req.provider.as_deref());

    let canonical_id = match model {
        None => {
            let (code, message, suggestions) = lookup_issue.unwrap_or_else(|| {
                let suggestions = fuzzy::top_matches(state, &req.model, 5, 0.7)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect();
                (
                    "MODEL_NOT_FOUND".to_string(),
                    format!("'{}' is not a known model id or alias", req.model),
                    suggestions,
                )
            });
            errors.push(ValidationIssue {
                code,
                message,
                suggestions,
                parameter: None,
                modality: None,
                direction: None,
            });
            None
        }
        Some(m) => {
            let id = m.id.clone();
            let replacement: Vec<String> = m
                .replacement
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| vec![s.to_string()])
                .unwrap_or_default();

            match m.status {
                ModelStatus::Unknown => {
                    warnings.push(ValidationIssue {
                        code: "MODEL_STATUS_UNKNOWN".to_string(),
                        message: format!("'{}' has no verified lifecycle status", id),
                        suggestions: replacement,
                        parameter: None,
                        modality: None,
                        direction: None,
                    });
                }
                ModelStatus::Retired => {
                    errors.push(ValidationIssue {
                        code: "MODEL_RETIRED".to_string(),
                        message: format!("'{}' has been retired and is no longer available", id),
                        suggestions: replacement,
                        parameter: None,
                        modality: None,
                        direction: None,
                    });
                }
                ModelStatus::Deprecated => {
                    warnings.push(ValidationIssue {
                        code: "MODEL_DEPRECATED".to_string(),
                        message: format!("'{}' is deprecated", id),
                        suggestions: replacement,
                        parameter: None,
                        modality: None,
                        direction: None,
                    });
                }
                ModelStatus::Deprecating => {
                    warnings.push(ValidationIssue {
                        code: "MODEL_DEPRECATING".to_string(),
                        message: format!("'{}' is being deprecated soon", id),
                        suggestions: replacement,
                        parameter: None,
                        modality: None,
                        direction: None,
                    });
                }
                ModelStatus::Active => {}
            }

            if let Some(ref req_provider) = req.provider
                && m.provider != req_provider.as_str()
            {
                errors.push(ValidationIssue {
                    code: "PROVIDER_MISMATCH".to_string(),
                    message: format!(
                        "'{}' belongs to provider '{}', not '{}'",
                        id, m.provider, req_provider
                    ),
                    suggestions: vec![],
                    parameter: None,
                    modality: None,
                    direction: None,
                });
            }

            validate_parameters(m, &req, &mut errors, &mut warnings);
            validate_modalities(m, &req, &mut errors, &mut warnings);

            Some(id)
        }
    };

    let valid = errors.is_empty();
    let body = ApiResponse::ok_with_context(
        ValidateResponse {
            valid,
            canonical_id,
            errors,
            warnings,
        },
        &context,
    );
    let status = if valid {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    Ok((status, Json(body)).into_response())
}

type LookupIssue = (String, String, Vec<String>);

fn resolve_model<'a>(
    state: &'a AppState,
    identity: &str,
    requested_provider: Option<&str>,
) -> (Option<&'a Model>, Option<LookupIssue>) {
    // Accept a provider-qualified identity without changing the existing
    // optional `provider` request field. If both are supplied, they must agree.
    let (qualified_provider, model_id) = identity
        .split_once('/')
        .filter(|(provider, _)| state.providers_by_id.contains_key(*provider))
        .map_or((None, identity), |(provider, id)| (Some(provider), id));
    if let (Some(qualified), Some(requested)) = (qualified_provider, requested_provider)
        && qualified != requested
    {
        return (
            None,
            Some((
                "PROVIDER_MISMATCH".to_string(),
                format!(
                    "qualified model provider '{}' does not match requested provider '{}'",
                    qualified, requested
                ),
                vec![],
            )),
        );
    }
    let provider = qualified_provider.or(requested_provider);

    if let Some(indices) = state.model_indices_by_id.get(model_id) {
        let candidates: Vec<&Model> = indices
            .iter()
            .filter_map(|index| state.models.get(*index))
            .collect();
        if let Some(provider) = provider {
            let matching: Vec<&Model> = candidates
                .iter()
                .copied()
                .filter(|model| model.provider == provider)
                .collect();
            if let [model] = matching.as_slice() {
                return (Some(*model), None);
            }
            if matching.len() > 1 {
                return (
                    None,
                    Some((
                        "AMBIGUOUS_MODEL_ID".to_string(),
                        format!(
                            "'{}/{}' identifies duplicate catalog records",
                            provider, model_id
                        ),
                        vec![format!("{}/{}", provider, model_id)],
                    )),
                );
            }
            if candidates.len() > 1 {
                return (
                    None,
                    Some((
                        "PROVIDER_MISMATCH".to_string(),
                        format!(
                            "'{}' has no catalog model owned by provider '{}'",
                            model_id, provider
                        ),
                        candidates
                            .iter()
                            .map(|model| format!("{}/{}", model.provider, model.id))
                            .collect(),
                    )),
                );
            }
            if candidates.len() == 1 {
                let model = candidates[0];
                return (
                    None,
                    Some((
                        "PROVIDER_MISMATCH".to_string(),
                        format!(
                            "'{}' belongs to provider '{}', not '{}'",
                            model.id, model.provider, provider
                        ),
                        vec![],
                    )),
                );
            }
        } else if candidates.len() == 1 {
            return (Some(candidates[0]), None);
        }
        if candidates.len() > 1 {
            let suggestions = candidates
                .iter()
                .map(|model| format!("{}/{}", model.provider, model.id))
                .collect();
            return (
                None,
                Some((
                    "AMBIGUOUS_MODEL_ID".to_string(),
                    format!("'{}' identifies more than one provider model", model_id),
                    suggestions,
                )),
            );
        }
    }

    let alias = state
        .aliases
        .get(identity)
        .or_else(|| state.aliases.get(model_id));
    let Some(canonical) = alias else {
        return (None, None);
    };
    let (target_provider, target_id) = canonical
        .split_once('/')
        .filter(|(target_provider, _)| state.providers_by_id.contains_key(*target_provider))
        .map_or((None, canonical.as_str()), |(provider, id)| {
            (Some(provider), id)
        });
    if let (Some(target), Some(requested)) = (target_provider, provider)
        && target != requested
    {
        return (
            None,
            Some((
                "PROVIDER_MISMATCH".to_string(),
                format!(
                    "alias '{}' resolves to provider '{}', not requested provider '{}'",
                    identity, target, requested
                ),
                vec![canonical.clone()],
            )),
        );
    }
    let provider = target_provider.or(provider);
    let Some(indices) = state.model_indices_by_id.get(target_id) else {
        return (None, None);
    };
    let candidates: Vec<&Model> = indices
        .iter()
        .filter_map(|index| state.models.get(*index))
        .collect();
    if let Some(provider) = provider {
        let matching: Vec<&Model> = candidates
            .iter()
            .copied()
            .filter(|model| model.provider == provider)
            .collect();
        if let [model] = matching.as_slice() {
            return (Some(*model), None);
        }
        if matching.len() > 1 {
            return (
                None,
                Some((
                    "AMBIGUOUS_MODEL_ID".to_string(),
                    format!("alias '{}' resolves to duplicate catalog records", identity),
                    vec![format!("{}/{}", provider, target_id)],
                )),
            );
        }
        if !candidates.is_empty() {
            return (
                None,
                Some((
                    "PROVIDER_MISMATCH".to_string(),
                    format!(
                        "alias '{}' has no target model owned by provider '{}'",
                        identity, provider
                    ),
                    candidates
                        .iter()
                        .map(|model| format!("{}/{}", model.provider, model.id))
                        .collect(),
                )),
            );
        }
    } else if candidates.len() == 1 {
        return (Some(candidates[0]), None);
    }
    if candidates.len() > 1 {
        return (
            None,
            Some((
                "AMBIGUOUS_MODEL_ID".to_string(),
                format!("alias '{}' resolves to multiple provider models", identity),
                candidates
                    .iter()
                    .map(|model| format!("{}/{}", model.provider, model.id))
                    .collect(),
            )),
        );
    }
    if let Some(provider) = provider
        && let Some(model) = candidates.first()
    {
        return (
            None,
            Some((
                "PROVIDER_MISMATCH".to_string(),
                format!(
                    "alias '{}' resolves to provider '{}', not '{}'",
                    identity, model.provider, provider
                ),
                vec![],
            )),
        );
    }
    (None, None)
}

fn validate_parameters(
    model: &Model,
    req: &ValidateRequest,
    errors: &mut Vec<ValidationIssue>,
    warnings: &mut Vec<ValidationIssue>,
) {
    let Some(parameters) = &req.parameters else {
        return;
    };
    if let Some(
        state @ (crate::catalog::MetadataState::Unknown
        | crate::catalog::MetadataState::NotApplicable),
    ) = &model.parameters_state
    {
        let (code, reason) = match state {
            crate::catalog::MetadataState::Unknown => ("PARAMETER_SUPPORT_UNKNOWN", "is unknown"),
            crate::catalog::MetadataState::NotApplicable => {
                ("PARAMETER_SUPPORT_NOT_APPLICABLE", "is not applicable")
            }
            crate::catalog::MetadataState::Known => unreachable!(),
        };
        for parameter in parameters.keys() {
            warnings.push(ValidationIssue {
                code: code.to_string(),
                message: format!("parameter support for '{}' {}", parameter, reason),
                suggestions: vec![],
                parameter: Some(parameter.clone()),
                modality: None,
                direction: None,
            });
        }
        return;
    }

    for parameter in parameters.keys() {
        if model.parameters.rejected.iter().any(|p| p == parameter) {
            errors.push(ValidationIssue {
                code: "PARAMETER_REJECTED".to_string(),
                message: format!("parameter '{}' is rejected by this model", parameter),
                suggestions: vec![],
                parameter: Some(parameter.clone()),
                modality: None,
                direction: None,
            });
        } else if model
            .parameters
            .deprecated_for_this_model
            .iter()
            .any(|p| p == parameter)
        {
            warnings.push(ValidationIssue {
                code: "PARAMETER_DEPRECATED".to_string(),
                message: format!("parameter '{}' is deprecated for this model", parameter),
                suggestions: vec![],
                parameter: Some(parameter.clone()),
                modality: None,
                direction: None,
            });
        } else if !model.parameters.supported.iter().any(|p| p == parameter) {
            warnings.push(ValidationIssue {
                code: "PARAMETER_UNSUPPORTED".to_string(),
                message: format!(
                    "parameter '{}' is not listed as supported by this model",
                    parameter
                ),
                suggestions: vec![],
                parameter: Some(parameter.clone()),
                modality: None,
                direction: None,
            });
        }
    }
}

fn validate_modalities(
    model: &Model,
    req: &ValidateRequest,
    errors: &mut Vec<ValidationIssue>,
    warnings: &mut Vec<ValidationIssue>,
) {
    let Some(modalities) = &req.modalities else {
        return;
    };

    let state = model.modalities_state.as_ref();
    let unknown =
        model.modalities.is_none() || state == Some(&crate::catalog::MetadataState::Unknown);
    let not_applicable = state == Some(&crate::catalog::MetadataState::NotApplicable);
    if unknown || not_applicable {
        let (code, reason) = if not_applicable {
            ("MODALITY_SUPPORT_NOT_APPLICABLE", "is not applicable")
        } else {
            ("MODALITY_SUPPORT_UNKNOWN", "is unknown")
        };
        for (direction, requested) in [
            ("input", modalities.input.as_ref()),
            ("output", modalities.output.as_ref()),
        ] {
            if let Some(requested) = requested {
                for modality in requested {
                    warnings.push(ValidationIssue {
                        code: code.to_string(),
                        message: format!(
                            "{} modality support for '{}' {}",
                            direction, modality, reason
                        ),
                        suggestions: vec![],
                        parameter: None,
                        modality: Some(modality.clone()),
                        direction: Some(direction.to_string()),
                    });
                }
            }
        }
        return;
    }
    let Some(model_modalities) = &model.modalities else {
        return;
    };
    if let Some(requested) = &modalities.input {
        for modality in requested {
            if !model_modalities.input.iter().any(|m| m == modality) {
                errors.push(ValidationIssue {
                    code: "MODALITY_UNSUPPORTED".to_string(),
                    message: format!(
                        "input modality '{}' is not supported by this model",
                        modality
                    ),
                    suggestions: model_modalities.input.clone(),
                    parameter: None,
                    modality: Some(modality.clone()),
                    direction: Some("input".to_string()),
                });
            }
        }
    }

    if let Some(requested) = &modalities.output {
        for modality in requested {
            if !model_modalities.output.iter().any(|m| m == modality) {
                errors.push(ValidationIssue {
                    code: "MODALITY_UNSUPPORTED".to_string(),
                    message: format!(
                        "output modality '{}' is not supported by this model",
                        modality
                    ),
                    suggestions: model_modalities.output.clone(),
                    parameter: None,
                    modality: Some(modality.clone()),
                    direction: Some("output".to_string()),
                });
            }
        }
    }
}

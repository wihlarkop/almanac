use crate::observation::{
    Confidence, FieldState, ModelObservationBundle, ObservedField, PricingDimensionObservation,
    bound_excerpt,
};
use crate::sources::SourceKind;
use serde::{Deserialize, Serialize};

/// Independent verification lifecycle of an extracted field evidence item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    #[default]
    UnverifiedCandidate,
    CatalogVerified,
    Conflicting,
    Rejected,
}

/// Flattened pricing dimension metadata attached to pricing field evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricingDimensionMeta {
    pub meter: String,
    pub direction: String,
    pub modality: String,
    pub denomination: Option<String>,
    pub scale: Option<String>,
    pub qualifiers: Option<String>,
}

/// Details recorded when multiple sources disagree on a field value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictDetail {
    pub reason: String,
    pub competing_sources: Vec<String>,
}

/// Traceable per-field evidence record derived from an observation bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldEvidence {
    pub provider: String,
    pub model_id: String,
    pub field_id: String,
    pub source_url: String,
    pub source_kind: SourceKind,
    pub source_id: String,
    pub retrieved_at: String,
    pub parser_id: String,
    pub parser_version: String,
    pub raw_excerpt: Option<String>,
    pub normalized_value: serde_json::Value,
    pub confidence: Confidence,
    pub verification_status: VerificationStatus,
    /// Must never be populated from `retrieved_at` or `Confidence::Official`
    /// alone; only copied from an independently verified catalog record.
    pub verified_at: Option<String>,
    pub fetch_receipt_ref: Option<String>,
    pub pricing_dimension: Option<PricingDimensionMeta>,
    pub conflict: Option<ConflictDetail>,
}

/// Extract per-field evidence records from a `ModelObservationBundle`.
///
/// Newly scraped observations always receive
/// `verification_status: VerificationStatus::UnverifiedCandidate` and
/// `verified_at: None`, regardless of `Confidence`. Every `raw_excerpt` is
/// re-sanitized and bounded to at most 256 bytes on a UTF-8 char boundary.
pub fn extract_evidence_from_bundle(
    bundle: &ModelObservationBundle,
    fetch_receipt_ref: Option<&str>,
) -> Vec<FieldEvidence> {
    let mut out = Vec::new();

    if let Some(field) = &bundle.display_name {
        out.push(evidence_from_observed_field(
            bundle,
            "display_name",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.model_family {
        out.push(evidence_from_observed_field(
            bundle,
            "model_family",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    for field in &bundle.aliases {
        out.push(evidence_from_observed_field(
            bundle,
            "aliases",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.replacement {
        out.push(evidence_from_observed_field(
            bundle,
            "replacement",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.context_window {
        out.push(evidence_from_observed_field(
            bundle,
            "context_window",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.max_output_tokens {
        out.push(evidence_from_observed_field(
            bundle,
            "max_output_tokens",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.lifecycle_status {
        out.push(evidence_from_observed_field(
            bundle,
            "lifecycle_status",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.release_date {
        out.push(evidence_from_observed_field(
            bundle,
            "release_date",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.deprecation_date {
        out.push(evidence_from_observed_field(
            bundle,
            "deprecation_date",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.sunset_date {
        out.push(evidence_from_observed_field(
            bundle,
            "sunset_date",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.modalities {
        out.push(evidence_from_observed_field(
            bundle,
            "modalities",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    for field in &bundle.capabilities {
        match &field.state {
            FieldState::Known((capability_name, supported)) => {
                let field_id = format!("capabilities.{capability_name}");
                out.push(build_field_evidence(
                    bundle,
                    &field_id,
                    field,
                    serde_json::Value::Bool(*supported),
                    fetch_receipt_ref,
                    None,
                ));
            }
            FieldState::Unknown | FieldState::NotApplicable => {
                out.push(evidence_from_observed_field(
                    bundle,
                    "capabilities",
                    field,
                    fetch_receipt_ref,
                    None,
                ));
            }
        }
    }

    if let Some(field) = &bundle.parameters {
        out.push(evidence_from_observed_field(
            bundle,
            "parameters",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.endpoint_family {
        out.push(evidence_from_observed_field(
            bundle,
            "endpoint_family",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.supported_endpoint_families {
        out.push(evidence_from_observed_field(
            bundle,
            "supported_endpoint_families",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    if let Some(field) = &bundle.decision_api {
        out.push(evidence_from_observed_field(
            bundle,
            "decision_api",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    for field in &bundle.pricing_dimensions {
        let pricing_meta = match &field.state {
            FieldState::Known(dimension) => Some(pricing_dimension_meta(dimension)),
            FieldState::Unknown | FieldState::NotApplicable => None,
        };
        out.push(evidence_from_observed_field(
            bundle,
            "pricing",
            field,
            fetch_receipt_ref,
            pricing_meta,
        ));
    }

    if let Some(field) = &bundle.creator_attribution {
        out.push(evidence_from_observed_field(
            bundle,
            "creator_attribution",
            field,
            fetch_receipt_ref,
            None,
        ));
    }

    out
}

fn evidence_from_observed_field<T: Serialize>(
    bundle: &ModelObservationBundle,
    field_id: &str,
    field: &ObservedField<T>,
    fetch_receipt_ref: Option<&str>,
    pricing_dimension: Option<PricingDimensionMeta>,
) -> FieldEvidence {
    let normalized_value = match &field.state {
        FieldState::Known(value) => serde_json::to_value(value).unwrap_or(serde_json::Value::Null),
        FieldState::Unknown => serde_json::json!({
            "state": "unknown",
            "unsupported_reason": field.unsupported_reason,
        }),
        FieldState::NotApplicable => serde_json::json!({
            "state": "not_applicable",
            "unsupported_reason": field.unsupported_reason,
        }),
    };

    build_field_evidence(
        bundle,
        field_id,
        field,
        normalized_value,
        fetch_receipt_ref,
        pricing_dimension,
    )
}

fn build_field_evidence<T>(
    bundle: &ModelObservationBundle,
    field_id: &str,
    field: &ObservedField<T>,
    normalized_value: serde_json::Value,
    fetch_receipt_ref: Option<&str>,
    pricing_dimension: Option<PricingDimensionMeta>,
) -> FieldEvidence {
    let bounded_excerpt = field
        .raw_excerpt
        .as_deref()
        .map(bound_excerpt)
        .filter(|s| !s.is_empty());

    FieldEvidence {
        provider: bundle.provider.clone(),
        model_id: bundle.model_id.clone(),
        field_id: field_id.to_string(),
        source_url: field.source_url.clone(),
        source_kind: field.source_kind,
        source_id: field.source_id.clone(),
        retrieved_at: field.retrieved_at.clone(),
        parser_id: field.parser_id.clone(),
        parser_version: field.parser_version.clone(),
        raw_excerpt: bounded_excerpt,
        normalized_value,
        confidence: field.confidence,
        verification_status: VerificationStatus::UnverifiedCandidate,
        // Never stamp verified_at from retrieved_at or Confidence::Official alone.
        verified_at: None,
        fetch_receipt_ref: fetch_receipt_ref.map(ToString::to_string),
        pricing_dimension,
        conflict: None,
    }
}

fn pricing_dimension_meta(obs: &PricingDimensionObservation) -> PricingDimensionMeta {
    PricingDimensionMeta {
        meter: serialize_compact_string(&obs.meter),
        direction: serialize_compact_string(&obs.direction),
        modality: serialize_compact_string(&obs.modality),
        denomination: obs.denomination.as_ref().map(serialize_compact_string),
        scale: obs.scale.as_ref().map(serialize_compact_string),
        qualifiers: serialize_optional_qualifiers(&obs.qualifiers),
    }
}

fn serialize_compact_string<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn serialize_optional_qualifiers<T: Serialize>(value: &T) -> Option<String> {
    let json = serde_json::to_value(value).ok()?;
    if is_empty_json(&json) {
        None
    } else {
        Some(match json {
            serde_json::Value::String(s) => s,
            other => other.to_string(),
        })
    }
}

fn is_empty_json(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => s.is_empty(),
        serde_json::Value::Array(items) => items.is_empty(),
        serde_json::Value::Object(map) => map.values().all(is_empty_json),
        serde_json::Value::Bool(_) | serde_json::Value::Number(_) => false,
    }
}

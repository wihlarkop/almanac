use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub provider: String,
    #[serde(default)]
    pub status: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    #[serde(default)]
    pub pricing: Option<PricingEntry>,
    /// Catalog confidence ("official", "inferred", "community", ...). Drives how
    /// the diff treats scraped price drift: verified `official` values are
    /// protected (drift is only flagged for human review), while `inferred`
    /// stubs are safe to enrich.
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub pricing_state: Option<PricingState>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PricingState {
    Published,
    Free,
    NotPublished,
    NotApplicable,
    #[default]
    Unknown,
}

impl CatalogEntry {
    /// Whether this entry's data is human-verified and must not be overwritten
    /// by a scraped value without review.
    pub fn is_official(&self) -> bool {
        self.confidence == "official"
    }

    /// Match the API's BE-02 compatibility normalization for legacy records.
    /// Historical all-zero pricing remains unknown unless explicitly marked free.
    pub fn effective_pricing_state(&self) -> PricingState {
        self.pricing_state.unwrap_or_else(|| match &self.pricing {
            None => PricingState::Unknown,
            Some(p) if p.is_all_zero_or_missing() => PricingState::Unknown,
            Some(_) => PricingState::Published,
        })
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct PricingEntry {
    #[serde(default)]
    pub currency: Option<String>,
    pub input: Option<f64>,
    pub output: Option<f64>,
    #[serde(default)]
    pub per_minute: Option<f64>,
    #[serde(default)]
    pub per_million_chars: Option<f64>,
}

impl PricingEntry {
    fn is_all_zero_or_missing(&self) -> bool {
        [
            self.input,
            self.output,
            self.per_minute,
            self.per_million_chars,
        ]
        .into_iter()
        .flatten()
        .all(|value| value == 0.0)
    }
}

impl CatalogEntry {
    pub fn input_price(&self) -> Option<f64> {
        self.pricing.as_ref()?.input
    }
    pub fn output_price(&self) -> Option<f64> {
        self.pricing.as_ref()?.output
    }
}

pub fn load_catalog(models_dir: &Path) -> Result<HashMap<String, CatalogEntry>> {
    anyhow::ensure!(
        models_dir.is_dir(),
        "catalog root is missing or unreadable: {}",
        models_dir.display()
    );
    let mut map = HashMap::new();
    for entry in WalkDir::new(models_dir).into_iter() {
        let entry = entry.with_context(|| format!("walking catalog {}", models_dir.display()))?;
        if !entry.file_type().is_file() || entry.path().extension().is_none_or(|ext| ext != "yaml")
        {
            continue;
        }
        let content = std::fs::read_to_string(entry.path())
            .with_context(|| format!("reading {}", entry.path().display()))?;
        let model: CatalogEntry = serde_saphyr::from_str(&content)
            .with_context(|| format!("parsing {}", entry.path().display()))?;
        let relative = entry.path().strip_prefix(models_dir)?;
        let path_provider = relative
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        let file_id = entry.path().file_stem().and_then(|s| s.to_str());
        anyhow::ensure!(
            path_provider == Some(model.provider.as_str()),
            "provider/path mismatch for {}",
            entry.path().display()
        );
        anyhow::ensure!(
            file_id == Some(model.id.as_str()),
            "model id/path mismatch for {}",
            entry.path().display()
        );
        anyhow::ensure!(
            !map.contains_key(&model.id),
            "duplicate catalog model id: {}",
            model.id
        );
        map.insert(model.id.clone(), model);
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(input: Option<f64>, per_minute: Option<f64>) -> CatalogEntry {
        CatalogEntry {
            id: "m".into(),
            provider: "p".into(),
            status: "active".into(),
            context_window: None,
            max_output_tokens: None,
            pricing: Some(PricingEntry {
                currency: Some("USD".into()),
                input,
                output: None,
                per_minute,
                per_million_chars: None,
            }),
            confidence: "official".into(),
            pricing_state: Some(PricingState::Published),
        }
    }

    #[test]
    fn input_price_does_not_fall_back_to_a_different_billing_unit() {
        // Audio minute rates cannot be compared to per-token observations.
        assert_eq!(entry(None, Some(0.0065)).input_price(), None);
    }

    #[test]
    fn input_price_prefers_a_real_token_price() {
        assert_eq!(entry(Some(0.95), Some(0.0065)).input_price(), Some(0.95));
    }

    #[test]
    fn input_price_keeps_zero_as_a_value_when_explicitly_present() {
        assert_eq!(entry(Some(0.0), Some(0.0065)).input_price(), Some(0.0));
    }

    #[test]
    fn explicit_null_and_omitted_pricing_load_as_unknown() {
        for yaml in [
            "id: m\nprovider: p\npricing: null\n",
            "id: m\nprovider: p\n",
        ] {
            let parsed: CatalogEntry = serde_saphyr::from_str(yaml).unwrap();
            assert!(parsed.pricing.is_none());
            assert_eq!(parsed.pricing_state, None);
            assert_eq!(parsed.effective_pricing_state(), PricingState::Unknown);
            assert_eq!(parsed.input_price(), None);
        }
    }

    #[test]
    fn pricing_state_normalization_matches_api_legacy_semantics() {
        let cases = [
            (
                "pricing: { currency: USD, input: 1.25 }",
                None,
                PricingState::Published,
            ),
            (
                "pricing: { currency: USD, input: 0, output: 0 }",
                None,
                PricingState::Unknown,
            ),
            ("pricing: null", None, PricingState::Unknown),
            ("", None, PricingState::Unknown),
            (
                "pricing: null\npricing_state: unknown",
                Some(PricingState::Unknown),
                PricingState::Unknown,
            ),
            (
                "pricing: { currency: USD, input: 0, output: 0 }\npricing_state: free",
                Some(PricingState::Free),
                PricingState::Free,
            ),
            (
                "pricing: null\npricing_state: not_published",
                Some(PricingState::NotPublished),
                PricingState::NotPublished,
            ),
            (
                "pricing: null\npricing_state: not_applicable",
                Some(PricingState::NotApplicable),
                PricingState::NotApplicable,
            ),
        ];

        for (fields, expected_explicit, expected_effective) in cases {
            let yaml = format!("id: m\nprovider: p\n{fields}\n");
            let parsed: CatalogEntry = serde_saphyr::from_str(&yaml).unwrap();
            assert_eq!(parsed.pricing_state, expected_explicit, "{fields}");
            assert_eq!(
                parsed.effective_pricing_state(),
                expected_effective,
                "{fields}"
            );
        }
    }
}

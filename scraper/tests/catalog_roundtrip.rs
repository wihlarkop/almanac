use almanac_scraper::catalog::load_catalog;
use almanac_scraper::diff::diff;
use almanac_scraper::model::ScrapedModel;
use almanac_scraper::writer::write_model;
use serde_json::Value;
use std::fs;

#[test]
fn writer_output_validates_loads_and_diffs_on_the_next_run() {
    let root = tempfile::tempdir().unwrap();
    let models_dir = root.path().join("models");
    let candidate = ScrapedModel {
        id: "roundtrip-fixture".into(),
        provider: "example-provider".into(),
        display_name: Some("Roundtrip fixture".into()),
        source_url: "https://example.com/models".into(),
        ..Default::default()
    };

    let path = write_model(&candidate, &models_dir, "2026-12-16").unwrap();
    let yaml = fs::read_to_string(path).unwrap();
    let value: Value = serde_yaml::from_str(&yaml).unwrap();
    let schema_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("schema/model.schema.json");
    let schema: Value = serde_json::from_slice(&fs::read(schema_path).unwrap()).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(
        validator.is_valid(&value),
        "writer YAML must satisfy model schema"
    );

    let catalog = load_catalog(&models_dir).unwrap();
    let loaded = catalog.get("roundtrip-fixture").unwrap();
    assert!(loaded.pricing.is_none());
    assert_eq!(
        loaded.effective_pricing_state(),
        almanac_scraper::catalog::PricingState::Unknown
    );

    let next_run = diff(std::slice::from_ref(&candidate), &catalog);
    assert!(
        next_run.is_empty(),
        "the next run must not rediscover the written candidate"
    );
}

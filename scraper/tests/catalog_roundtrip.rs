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
    let value: Value = serde_saphyr::from_str_with_options(
        &yaml,
        serde_saphyr::options! { strict_booleans: true },
    )
    .unwrap();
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

#[test]
fn loader_normalizes_legacy_and_explicit_pricing_states() {
    use almanac_scraper::catalog::PricingState;

    let root = tempfile::tempdir().unwrap();
    let provider_dir = root.path().join("models/example-provider");
    fs::create_dir_all(&provider_dir).unwrap();
    let fixtures = [
        (
            "positive",
            "pricing: { currency: USD, input: 1.25 }",
            PricingState::Published,
        ),
        (
            "legacy-zero",
            "pricing: { currency: USD, input: 0, output: 0 }",
            PricingState::Unknown,
        ),
        ("null", "pricing: null", PricingState::Unknown),
        ("omitted", "", PricingState::Unknown),
        (
            "unknown",
            "pricing: null\npricing_state: unknown",
            PricingState::Unknown,
        ),
        (
            "free",
            "pricing: { currency: USD, input: 0, output: 0 }\npricing_state: free",
            PricingState::Free,
        ),
        (
            "not-published",
            "pricing: null\npricing_state: not_published",
            PricingState::NotPublished,
        ),
        (
            "not-applicable",
            "pricing: null\npricing_state: not_applicable",
            PricingState::NotApplicable,
        ),
    ];
    for (id, fields, _) in fixtures {
        fs::write(
            provider_dir.join(format!("{id}.yaml")),
            format!("id: \"{id}\"\nprovider: example-provider\n{fields}\n"),
        )
        .unwrap();
    }

    let loaded = load_catalog(&root.path().join("models")).unwrap();
    for (id, _, expected) in fixtures {
        assert_eq!(loaded[id].effective_pricing_state(), expected, "{id}");
    }
}

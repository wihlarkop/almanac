use std::fs;
use std::process::Command;

#[test]
fn write_flag_fails_before_network_access() {
    let output = Command::new(env!("CARGO_BIN_EXE_scraper"))
        .args([
            "--provider",
            "all",
            "--write",
            "--root",
            "Z:\\path-that-does-not-exist",
        ])
        .output()
        .expect("run scraper binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("candidate writes are disabled"), "{stderr}");
    assert!(
        !stderr.contains("unknown provider"),
        "write guard must run before other work: {stderr}"
    );
}

#[test]
fn known_unregistered_provider_writes_report_without_fetching() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let report_path = temp.path().join("report.json");
    let output = Command::new(env!("CARGO_BIN_EXE_scraper"))
        .args(["--provider", "haiper", "--root", "..", "--report-json"])
        .arg(&report_path)
        .output()
        .expect("run scraper binary");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(report_path).expect("read report"))
            .expect("parse JSON report");
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["source_coverage"], "unverified");
    let provider = &report["providers"][0];
    assert_eq!(provider["id"], "haiper");
    assert_eq!(provider["registration"], "none");
    assert_eq!(provider["disposition"], "unregistered");
    assert_eq!(provider["source_coverage"], "unverified");
    assert!(provider.get("receipt").is_none());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Provider haiper: unregistered"), "{stdout}");
    assert!(
        !stdout.contains("Scraping"),
        "unregistered provider must not dispatch: {stdout}"
    );
}

#[test]
fn unknown_provider_fails_before_catalog_or_network_access() {
    let output = Command::new(env!("CARGO_BIN_EXE_scraper"))
        .args(["--provider", "not-a-provider", "--root", "Z:\\missing-root"])
        .output()
        .expect("run scraper binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unknown provider 'not-a-provider'"),
        "{stderr}"
    );
}

#[test]
fn workflow_is_manual_read_only_and_preserves_receipts() {
    let workflow = fs::read_to_string("../.github/workflows/scraper.yml")
        .expect("read workflow")
        .replace("\r\n", "\n");
    assert!(workflow.contains("workflow_dispatch:"));
    assert!(!workflow.contains("push:"));
    assert!(workflow.contains("permissions:\n  contents: read"));
    assert!(workflow.contains("--report-json scraper-report.json"));
    assert!(workflow.contains("if: always()"));
    assert!(workflow.contains("scraper-output.txt"));
    assert!(workflow.contains("scraper-report.json"));
    for forbidden in [
        "contents: write",
        "pull-requests: write",
        "--write",
        "git push",
        "git commit",
        "gh pr create",
        "git checkout -b",
        "git checkout ",
        "models/",
        "aliases.yaml",
        "cargo run -p almanac-validator",
        "already up to date",
    ] {
        assert!(
            !workflow.contains(forbidden),
            "forbidden workflow content: {forbidden}"
        );
    }
}

use assert_cmd::Command;
use serde_json::Value;

#[test]
fn doctor_reports_without_a_repo_and_exits_0() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::cargo_bin("qedseal")
        .unwrap()
        .env("QEDSEAL_HOME", dir.path().join("home"))
        .args(["--json", "-C"])
        .arg(dir.path())
        .arg("doctor")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["version"], qedseal::VERSION);
    let checks = v["checks"].as_array().unwrap();
    let repo = checks.iter().find(|c| c["name"] == "repository").unwrap();
    assert_eq!(repo["ok"], false);
    let key = checks.iter().find(|c| c["name"] == "receipt key").unwrap();
    assert_eq!(key["ok"], false);
}

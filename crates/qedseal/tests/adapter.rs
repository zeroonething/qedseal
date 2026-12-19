//! The adapter client against fake adapters written in a few lines of Node,
//! which is also the proof that any process speaking the protocol plugs in.

use qedseal::adapter::AdapterClient;
use qedseal::core::config::QedConfig;
use qedseal::core::errors::ErrorKind;
use qedseal::core::types::{RunSettings, Verdict};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A fake adapter: answers every request from a fixed table.
const FAKE: &str = r#"
const rl = require("readline").createInterface({ input: process.stdin });
const mode = process.argv[2] || "ok";
rl.on("line", (line) => {
  const req = JSON.parse(line);
  const reply = (body) => process.stdout.write(JSON.stringify({ id: req.id, ...body }) + "\n");
  if (mode === "silent") return;
  if (mode === "crash") process.exit(7);
  switch (req.method) {
    case "detect": return reply({ result: { supported: true, reasons: ["fake adapter"], suggested: { flavour: "fake" } } });
    case "toolVersions": return reply({ result: [{ name: "fake", version: "9.9.9" }] });
    case "t0": return reply({ result: [{ tier: "T0", step: "fake-types", verdict: "accepted", summary: "ok: " + req.params.changedFiles.join(",") }] });
    case "t1": return reply({ error: { kind: "tool-missing", message: "no tests here", next: "add tests" } });
    case "shutdown": reply({ result: {} }); return process.exit(0);
    default: return reply({ error: { kind: "usage", message: "unknown method" } });
  }
});
"#;

fn fake(dir: &Path, mode: &str) -> QedConfig {
    std::fs::write(dir.join("fake-adapter.cjs"), FAKE).unwrap();
    let mut c = QedConfig::typescript_default();
    c.adapter.id = "fake".into();
    c.adapter.command = vec!["node".into(), "fake-adapter.cjs".into(), mode.into()];
    c
}

fn quick() -> RunSettings {
    RunSettings {
        step_timeout_ms: 500,
        ..RunSettings::default()
    }
}

#[test]
fn a_fake_adapter_plugs_in_through_config() {
    let dir = tempfile::tempdir().unwrap();
    let config = fake(dir.path(), "ok");
    let mut a = AdapterClient::spawn(dir.path(), &config).unwrap();
    let d = a.detect().unwrap();
    assert!(d.supported);
    assert_eq!(d.suggested["flavour"], "fake");
    assert_eq!(a.tool_versions().unwrap()[0].version, "9.9.9");
    let steps = a.t0(&quick(), &["src/a.ts".into()], &[]).unwrap();
    assert_eq!(steps[0].verdict, Verdict::Accepted);
    assert_eq!(steps[0].summary, "ok: src/a.ts");
    a.shutdown();
}

#[test]
fn adapter_errors_carry_kind_and_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = AdapterClient::spawn(dir.path(), &fake(dir.path(), "ok")).unwrap();
    let err = a.t1(&quick(), &[], &[]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::AdapterFailed);
    assert!(err.message.contains("tool-missing"));
    assert_eq!(err.next.as_deref(), Some("add tests"));
}

#[test]
fn a_silent_adapter_times_out_as_adapter_failed() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = AdapterClient::spawn(dir.path(), &fake(dir.path(), "silent")).unwrap();
    let started = std::time::Instant::now();
    let err = a
        .request::<serde_json::Value>("detect", serde_json::json!({}), Duration::from_millis(400))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::AdapterFailed);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_crashing_adapter_is_adapter_failed() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = AdapterClient::spawn(dir.path(), &fake(dir.path(), "crash")).unwrap();
    assert_eq!(a.detect().unwrap_err().kind, ErrorKind::AdapterFailed);
}

#[test]
fn a_missing_adapter_says_how_to_install_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = QedConfig::typescript_default();
    c.adapter.command = vec!["qedseal-no-such-adapter".into()];
    let err = AdapterClient::spawn(dir.path(), &c).err().unwrap();
    assert_eq!(err.kind, ErrorKind::AdapterFailed);
    assert!(err.next.is_some());
}

#[test]
fn the_real_typescript_adapter_detects_a_ts_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tsconfig.json"), "{}").unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        r#"{"name":"x","type":"module","devDependencies":{"typescript":"6.0.3","vitest":"*"}}"#,
    )
    .unwrap();
    let mut c = QedConfig::typescript_default();
    c.adapter.command = vec![
        "node".into(),
        repo_root()
            .join("adapters/typescript/dist/main.js")
            .display()
            .to_string(),
    ];
    let mut a = AdapterClient::spawn(dir.path(), &c).unwrap();
    let d = a.detect().unwrap();
    assert!(d.supported, "{:?}", d.reasons);
    a.shutdown();
}

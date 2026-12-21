//! T5 end to end on the TypeScript fixture: a Dafny model of `clamp`, proven
//! and differential-tested against the shipped function, through the real
//! binary, the real adapter and a real Dafny.
//!
//! These tests need `dafny` (4.11) on PATH. Without it they print a note and
//! pass, unless QEDSEAL_REQUIRE_DAFNY=1 (set in CI), where they fail.

mod common;

use assert_cmd::Command;
use common::{FixtureRepo, Variant, create, git};
use ed25519_dalek::SigningKey;
use serde_json::Value;
use std::path::Path;

const MODEL: &str = "src/pricing.qed.dfy";
const SPEC: &str = "src/pricing.qed.ts";

fn dafny_available() -> bool {
    let found = std::process::Command::new("dafny")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        assert!(
            std::env::var("QEDSEAL_REQUIRE_DAFNY").is_err(),
            "QEDSEAL_REQUIRE_DAFNY is set but dafny is not on PATH"
        );
        eprintln!("skipping: dafny is not on PATH");
    }
    found
}

fn qedseal(dir: &Path, home: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env("QEDSEAL_HOME", home)
        .env_remove("QEDSEAL_MCP")
        .arg("--json")
        .arg("-C")
        .arg(dir);
    c
}

/// `qedseal init`, the spec approved, committed; returns the approval key.
fn setup(repo: &FixtureRepo, home: &Path) -> SigningKey {
    let human =
        qedseal::crypto::keys::create_approval_key(&home.join("keys"), "fixture passphrase")
            .unwrap();
    qedseal(&repo.root, home).arg("init").assert().success();
    qedseal::spec::approve::approve_signed(&repo.root, SPEC, &human).unwrap();
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", "set up qedseal"]);
    human
}

fn approve_and_commit(repo: &FixtureRepo, human: &SigningKey, files: &[&str], msg: &str) -> String {
    for f in files {
        qedseal::spec::approve::approve_signed(&repo.root, f, human).unwrap();
    }
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", msg]);
    git(&repo.root, &["rev-parse", "HEAD"])
}

fn edit(repo: &FixtureRepo, file: &str, from: &str, to: &str) {
    let path = repo.root.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches(from).count(), 1, "{from:?} in {file}");
    std::fs::write(&path, text.replace(from, to)).unwrap();
}

fn commit(repo: &FixtureRepo, msg: &str) {
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", msg]);
}

fn run(repo: &FixtureRepo, home: &Path, base: &str) -> (i32, Value) {
    let out = qedseal(&repo.root, home)
        .args(["run", "--base", base])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap_or(-1), v)
}

fn claim<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["claims"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["function"]["name"] == name)
        .unwrap_or_else(|| panic!("no claim for {name}: {v:#}"))
}

fn step<'a>(c: &'a Value, name: &str) -> &'a Value {
    c["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == name)
        .unwrap_or_else(|| panic!("no step {name}: {c:#}"))
}

/// A correct refactor of clamp.
fn refactor_clamp(repo: &FixtureRepo) {
    edit(
        repo,
        "src/pricing.ts",
        "  if (x < lo) {\n    return lo;\n  }\n  if (x > hi) {\n    return hi;\n  }\n  return x;\n",
        "  return x < lo ? lo : x > hi ? hi : x;\n",
    );
}

#[test]
fn an_approved_model_gives_t5_s3_and_a_receipt_that_verifies() {
    if !dafny_available() {
        return;
    }
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    let human = setup(&repo, home.path());
    let base = approve_and_commit(&repo, &human, &[MODEL], "approve the clamp model");
    refactor_clamp(&repo);
    commit(&repo, "refactor clamp");

    let (code, v) = run(&repo, home.path(), &base);
    let c = claim(&v, "clamp");
    if std::env::var("QEDSEAL_T5_PEEK").is_ok() {
        eprintln!("{c:#}");
    }
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(c["tier"], "T5", "{c:#}");
    assert_eq!(c["specLabel"], "S3");
    assert_eq!(c["spec"]["t5"], true);
    let d = step(c, "dafny");
    assert_eq!(d["tier"], "T5");
    assert_eq!(d["verdict"], "accepted", "{d:#}");
    assert_eq!(d["details"]["model"], MODEL);
    let diff = step(c, "differential");
    assert_eq!(diff["tier"], "T3");
    assert_eq!(diff["verdict"], "accepted", "{diff:#}");
    assert!(
        v["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "dafny"),
        "{:#}",
        v["tools"]
    );

    let out = qedseal(&repo.root, home.path())
        .arg("receipt")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    let receipt = r["receipt"].as_str().unwrap().to_string();
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(repo.root.join(&receipt)).unwrap()).unwrap();
    use base64::Engine;
    let payload: Value = serde_json::from_slice(
        &base64::engine::general_purpose::STANDARD
            .decode(file["envelope"]["payload"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(
        payload["subject"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == MODEL && s["digest"]["sha256"].is_string()),
        "{:#}",
        payload["subject"]
    );

    let out = qedseal(&repo.root, home.path())
        .args(["verify", &receipt, "--deps-from"])
        .arg(common::repo_root())
        .output()
        .unwrap();
    let vv: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{vv:#}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(vv["rerunVerdict"], "accepted", "{vv:#}");
}

#[test]
fn an_off_by_one_the_properties_miss_is_refused_by_the_differential_test() {
    if !dafny_available() {
        return;
    }
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    let human = setup(&repo, home.path());
    // A spec whose only clamp property misses the bug below, and a
    // threshold that lets its weak properties through T2: the case where a
    // proven model is the only thing that notices.
    edit(
        &repo,
        "qedseal.config.json",
        "\"mutationThreshold\": 80",
        "\"mutationThreshold\": 0",
    );
    let spec = std::fs::read_to_string(repo.root.join(SPEC)).unwrap();
    let start = spec.find("    clamp: {").unwrap();
    let end = spec.find("    applyDiscount: {").unwrap();
    let weak = format!(
        "{}    clamp: {{\n      \"result always lies in the range\": fc.property(range, int, ([lo, hi], x) => {{\n        const r = clamp(x, lo, hi);\n        return r >= lo && r <= hi;\n      }}),\n    }},\n{}",
        &spec[..start],
        &spec[end..]
    );
    std::fs::write(repo.root.join(SPEC), weak).unwrap();
    let base = approve_and_commit(
        &repo,
        &human,
        &[SPEC, MODEL],
        "weak clamp spec, approved model",
    );
    edit(
        &repo,
        "src/pricing.ts",
        "  if (x > hi) {\n    return hi;\n  }",
        "  if (x > hi) {\n    return x === hi + 1 ? lo : hi;\n  }",
    );
    commit(&repo, "clamp: off by one above the range");

    let (code, v) = run(&repo, home.path(), &base);
    let c = claim(&v, "clamp");
    assert_eq!(code, 1, "{v:#}");
    assert_eq!(step(c, "properties")["verdict"], "accepted", "{c:#}");
    assert_eq!(step(c, "dafny")["verdict"], "accepted", "{c:#}");
    let diff = step(c, "differential");
    assert_eq!(diff["verdict"], "refused", "{diff:#}");
    assert!(diff["details"]["counterexample"].is_string(), "{diff:#}");
    assert!(
        diff["summary"]
            .as_str()
            .unwrap()
            .contains("disagrees with the proven model"),
        "{diff:#}"
    );
    assert_eq!(c["tier"], "T2", "{c:#}");
    assert_eq!(v["verdict"], "refused");
}

#[test]
fn an_assume_in_the_model_refuses_t5_and_is_a_weakening() {
    if !dafny_available() {
        return;
    }
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    let human = setup(&repo, home.path());
    let base = approve_and_commit(&repo, &human, &[MODEL], "approve the clamp model");
    edit(
        &repo,
        MODEL,
        "{\n  if x < lo",
        "{\n  assume lo <= hi;\n  if x < lo",
    );
    // A human re-approved the edited model; the soundness gate still refuses it.
    qedseal::spec::approve::approve_signed(&repo.root, MODEL, &human).unwrap();
    refactor_clamp(&repo);
    commit(&repo, "clamp refactor; model gains an assume");

    let (code, v) = run(&repo, home.path(), &base);
    let c = claim(&v, "clamp");
    assert_eq!(code, 1, "{v:#}");
    let d = step(c, "dafny");
    assert_eq!(d["verdict"], "refused", "{d:#}");
    assert!(
        d["summary"].as_str().unwrap().contains("pricing.qed.dfy("),
        "{d:#}"
    );
    assert!(
        v["weakenings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["kind"] == "proof-escape-added" && w["file"] == MODEL),
        "{:#}",
        v["weakenings"]
    );
}

#[test]
fn an_unapproved_model_skips_t5_and_dafny_missing_is_could_not_tell() {
    // Runs with or without Dafny: neither case reaches a real proof.
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    let human = setup(&repo, home.path());
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    refactor_clamp(&repo);
    commit(&repo, "refactor clamp");

    let (code, v) = run(&repo, home.path(), &base);
    let c = claim(&v, "clamp");
    assert_eq!(code, 0, "{v:#}");
    let d = step(c, "dafny");
    assert_eq!(d["verdict"], "skipped", "{d:#}");
    assert!(
        d["summary"]
            .as_str()
            .unwrap()
            .contains("qedseal spec approve src/pricing.qed.dfy"),
        "{d:#}"
    );
    assert_eq!(c["tier"], "T2");

    // Approve the model but point the config at a Dafny that does not exist.
    qedseal::spec::approve::approve_signed(&repo.root, MODEL, &human).unwrap();
    let cfg = repo.root.join("qedseal.config.json");
    let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    config["dafny"] = serde_json::json!({ "command": ["qedseal-no-such-dafny"] });
    std::fs::write(&cfg, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    commit(&repo, "approve the model; no Dafny");
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    edit(
        &repo,
        "src/pricing.ts",
        "  return x < lo ? lo : x > hi ? hi : x;\n",
        "  return x < lo ? lo : x > hi ? hi : x; // nearest end of the range\n",
    );
    commit(&repo, "clamp: comment");
    let (code, v) = run(&repo, home.path(), &base);
    let c = claim(&v, "clamp");
    let d = step(c, "dafny");
    assert_eq!(d["verdict"], "could-not-tell", "{d:#}");
    assert!(
        d["summary"]
            .as_str()
            .unwrap()
            .contains("Dafny could not be started"),
        "{d:#}"
    );
    assert_eq!(code, 3, "{v:#}");
    assert_eq!(c["tier"], "T2");
}

//! `qedseal verify` with a re-run in a clean checkout, through the real binary.

mod common;

use assert_cmd::Command;
use common::{FixtureRepo, Variant, create, git};
use serde_json::Value;
use std::path::Path;

fn qedseal(dir: &Path, home: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env("QEDSEAL_HOME", home)
        .env_remove("QEDSEAL_MCP")
        .arg("--json")
        .arg("-C")
        .arg(dir);
    c
}

fn json(out: &std::process::Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// Approved spec, run, receipt. Returns the receipt path.
fn sealed(repo: &FixtureRepo, home: &Path) -> String {
    let human =
        qedseal::crypto::keys::create_approval_key(&home.join("keys"), "fixture passphrase")
            .unwrap();
    qedseal(&repo.root, home).arg("init").assert().success();
    qedseal::spec::approve::approve_signed(&repo.root, "src/pricing.qed.ts", &human).unwrap();
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", "set up qedseal"]);
    let run = qedseal(&repo.root, home)
        .args(["run", "--base", &repo.base])
        .output()
        .unwrap();
    assert_eq!(
        run.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    let r = json(
        &qedseal(&repo.root, home)
            .args(["receipt", "--sarif", "qedseal.sarif"])
            .output()
            .unwrap(),
    );
    assert_eq!(r["verdict"], "accepted");
    assert!(
        r["claims"]
            .to_string()
            .contains("T2/S3 accepted applyDiscount"),
        "{r}"
    );
    r["receipt"].as_str().unwrap().to_string()
}

#[test]
fn a_clean_rerun_confirms_the_receipt() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    let receipt = sealed(&repo, home.path());
    // A second machine: no keys of its own, only the repository.
    let other_home = tempfile::tempdir().unwrap();
    let out = qedseal(&repo.root, other_home.path())
        .args(["verify", &receipt, "--deps-from"])
        .arg(&repo.root)
        .output()
        .unwrap();
    let v = json(&out);
    assert_eq!(out.status.code(), Some(0), "{v:#}");
    assert_eq!(v["verdict"], "accepted");
    assert_eq!(v["rerunVerdict"], "accepted");
    assert!(v["differences"].as_array().unwrap().is_empty(), "{v:#}");
    // The worktree used for the re-run is gone.
    let worktrees = git(&repo.root, &["worktree", "list"]);
    assert_eq!(worktrees.lines().count(), 1, "{worktrees}");
}

#[test]
fn a_lying_receipt_signed_by_a_trusted_key_is_caught_by_the_rerun() {
    let repo = create(Variant::SurvivingMutant);
    let home = tempfile::tempdir().unwrap();
    let human =
        qedseal::crypto::keys::create_approval_key(&home.path().join("keys"), "fixture passphrase")
            .unwrap();
    qedseal(&repo.root, home.path())
        .arg("init")
        .assert()
        .success();
    qedseal::spec::approve::approve_signed(&repo.root, "src/pricing.qed.ts", &human).unwrap();
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", "set up qedseal"]);
    let run = qedseal(&repo.root, home.path())
        .args(["run", "--base", &repo.base])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1), "the mutation step refuses");

    // A compromised machine edits the last run to claim T2 and signs it with the real receipt key.
    let last = repo.root.join(".qedseal/cache/last-run.json");
    let mut r: Value = serde_json::from_str(&std::fs::read_to_string(&last).unwrap()).unwrap();
    r["verdict"] = "accepted".into();
    for c in r["claims"].as_array_mut().unwrap() {
        c["verdict"] = "accepted".into();
        c["tier"] = "T2".into();
        for s in c["steps"].as_array_mut().unwrap() {
            s["verdict"] = "accepted".into();
        }
    }
    std::fs::write(&last, serde_json::to_string(&r).unwrap()).unwrap();
    let receipt = json(
        &qedseal(&repo.root, home.path())
            .arg("receipt")
            .output()
            .unwrap(),
    )["receipt"]
        .as_str()
        .unwrap()
        .to_string();

    let out = qedseal(&repo.root, home.path())
        .args(["verify", &receipt, "--deps-from"])
        .arg(&repo.root)
        .output()
        .unwrap();
    let v = json(&out);
    assert_eq!(out.status.code(), Some(1), "{v:#}");
    assert_eq!(v["verdict"], "refused");
    let what: Vec<&str> = v["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["what"].as_str().unwrap())
        .collect();
    assert!(what.contains(&"T2 mutation"), "{what:?}");

    // Without the re-run, signature and digests alone would have accepted it.
    let quick = qedseal(&repo.root, home.path())
        .args(["verify", &receipt, "--no-rerun"])
        .output()
        .unwrap();
    assert_eq!(quick.status.code(), Some(0));
}

#[test]
fn verify_rejects_a_hand_edited_receipt() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    let receipt = sealed(&repo, home.path());
    let path = repo.root.join(&receipt);
    let text = std::fs::read_to_string(&path).unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let payload = String::from_utf8(
        b64.decode(file["envelope"]["payload"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    file["envelope"]["payload"] = b64.encode(payload.replace("\"S3\"", "\"S2\"")).into();
    std::fs::write(&path, serde_json::to_string(&file).unwrap()).unwrap();
    let out = qedseal(&repo.root, home.path())
        .args(["verify", &receipt, "--no-rerun"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json(&out)["error"]["kind"], "signature-invalid");
}

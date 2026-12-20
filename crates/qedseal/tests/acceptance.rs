//! Release acceptance checks that need the whole loop: the measured loop time,
//! no secrets in receipts or logs, offline local-key mode, and the two halves
//! of the cross-machine check CI runs on different machines.

mod common;

use assert_cmd::Command;
use common::{FixtureRepo, Variant, create, git};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The loop budget recorded in the README: one changed function, whole ladder.
const LOOP_BUDGET_SECS: u64 = 120;

const FAKE_SECRET: &str = "ghp_QEDSEALFAKESECRET0123456789abcdefXYZ";

fn qedseal(dir: &Path, home: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env("QEDSEAL_HOME", home)
        .env_remove("QEDSEAL_MCP")
        .arg("--json")
        .arg("-C")
        .arg(dir);
    c
}

fn setup(repo: &FixtureRepo, home: &Path) {
    let human =
        qedseal::crypto::keys::create_approval_key(&home.join("keys"), "fixture passphrase")
            .unwrap();
    qedseal(&repo.root, home).arg("init").assert().success();
    qedseal::spec::approve::approve_signed(&repo.root, "src/pricing.qed.ts", &human).unwrap();
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", "set up qedseal"]);
}

#[test]
fn the_loop_fits_the_budget_without_network_or_leaking_secrets() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());

    let started = Instant::now();
    // A secret in the environment, and proxies that would break any network call.
    let run = qedseal(&repo.root, home.path())
        .env("GITHUB_TOKEN", FAKE_SECRET)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .args(["--verbose", "run", "--base", &repo.base])
        .output()
        .unwrap();
    let secs = started.elapsed().as_secs_f64();
    println!("MEASURED: full ladder for one changed function took {secs:.1} s");
    assert_eq!(
        run.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    assert!(
        secs < LOOP_BUDGET_SECS as f64,
        "loop took {secs:.1} s, budget {LOOP_BUDGET_SECS} s"
    );

    let receipt = qedseal(&repo.root, home.path())
        .env("GITHUB_TOKEN", FAKE_SECRET)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .args(["receipt", "--sarif", "out.sarif"])
        .output()
        .unwrap();
    assert_eq!(receipt.status.code(), Some(0));
    let r: Value = serde_json::from_slice(&receipt.stdout).unwrap();

    let mut haystack = String::new();
    for out in [&run, &receipt] {
        haystack.push_str(&String::from_utf8_lossy(&out.stdout));
        haystack.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    for f in [
        repo.root.join(r["receipt"].as_str().unwrap()),
        repo.root.join(".qedseal/cache/last-run.json"),
        repo.root.join("out.sarif"),
    ] {
        let text = std::fs::read_to_string(&f).unwrap();
        // The payload is base64 inside the receipt; decode it too.
        haystack.push_str(&text);
        if let Ok(v) = serde_json::from_str::<Value>(&text)
            && let Some(p) = v["envelope"]["payload"].as_str()
        {
            use base64::Engine;
            haystack.push_str(&String::from_utf8_lossy(
                &base64::engine::general_purpose::STANDARD.decode(p).unwrap(),
            ));
        }
    }
    assert!(!haystack.contains(FAKE_SECRET), "the secret leaked");
    assert!(
        !haystack.contains("GITHUB_TOKEN"),
        "environment variable names must not appear either"
    );
}

fn xm_dir() -> PathBuf {
    PathBuf::from(std::env::var("QEDSEAL_XM_DIR").expect("set QEDSEAL_XM_DIR"))
}

/// First half of the cross-machine check (CI job receipt-produce).
#[test]
#[ignore = "run by scripts/cross-machine-verify.sh"]
fn cross_machine_produce() {
    let out = xm_dir();
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    qedseal(&repo.root, home.path())
        .args(["run", "--base", &repo.base])
        .assert()
        .success();
    // QEDSEAL_XM_SIGN=sigstore makes the keyless variant (CI job sigstore-produce).
    let sign = std::env::var("QEDSEAL_XM_SIGN").unwrap_or_else(|_| "local".into());
    let receipt = qedseal(&repo.root, home.path())
        .args(["receipt", "--sign", &sign])
        .output()
        .unwrap();
    assert_eq!(
        receipt.status.code(),
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&receipt.stdout),
        String::from_utf8_lossy(&receipt.stderr)
    );
    let r: Value = serde_json::from_slice(&receipt.stdout).unwrap();
    std::fs::write(
        repo.root.join("RECEIPT_PATH"),
        r["receipt"].as_str().unwrap(),
    )
    .unwrap();
    if sign == "sigstore" {
        assert_eq!(r["signedWith"], "sigstore", "{r}");
        assert!(r["rekorLogIndex"].as_u64().is_some(), "{r}");
        let identity = r["identity"].as_str().unwrap();
        // The workflow, at any ref, is what a verifier trusts.
        let workflow = identity.split('@').next().unwrap();
        std::fs::write(repo.root.join("TRUST_IDENTITY"), workflow).unwrap();
        // Keep a copy of the receipt for the offline tests in tests/sigstore.rs.
        std::fs::copy(
            repo.root.join(r["receipt"].as_str().unwrap()),
            out.join("sigstore-receipt.json"),
        )
        .unwrap();
        keyless_checks(&repo, home.path(), r["receipt"].as_str().unwrap(), workflow);
    }
    std::fs::remove_file(repo.root.join("node_modules")).unwrap();
    let status = std::process::Command::new("tar")
        .arg("-cf")
        .arg(out.join("repo.tar"))
        .arg("-C")
        .arg(&repo.root)
        .arg(".")
        .status()
        .unwrap();
    assert!(status.success());
    println!("produced {} for commit {}", r["receipt"], r["commit"]);
}

/// Second half (CI job receipt-verify, on another machine and OS).
#[test]
#[ignore = "run by scripts/cross-machine-verify.sh"]
fn cross_machine_verify() {
    let out = xm_dir();
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new("tar")
        .arg("-xf")
        .arg(out.join("repo.tar"))
        .arg("-C")
        .arg(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    let receipt = std::fs::read_to_string(dir.path().join("RECEIPT_PATH")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut cmd = qedseal(dir.path(), home.path());
    cmd.args(["verify", receipt.trim(), "--deps-from"])
        .arg(common::repo_root());
    if let Ok(workflow) = std::fs::read_to_string(dir.path().join("TRUST_IDENTITY")) {
        cmd.args(["--trust-identity", workflow.trim()]);
    }
    let result = cmd.output().unwrap();
    let v: Value = serde_json::from_slice(&result.stdout).unwrap_or(Value::Null);
    println!("{v:#}");
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(v["verdict"], "accepted");
    assert_eq!(v["rerunVerdict"], "accepted");
}

/// Keyless receipt checks that need the real Sigstore services, run right
/// after signing in CI: a trusted workflow verifies; no trust, the wrong
/// workflow, a swapped payload, and a damaged bundle are each refused.
fn keyless_checks(repo: &FixtureRepo, home: &Path, receipt: &str, workflow: &str) {
    let verify = |path: &str, extra: &[&str]| {
        let out = qedseal(&repo.root, home)
            .args(["verify", path, "--no-rerun"])
            .args(extra)
            .output()
            .unwrap();
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code(), text)
    };
    let (code, text) = verify(receipt, &["--trust-identity", workflow]);
    assert_eq!(code, Some(0), "trusted workflow: {text}");
    let (code, text) = verify(receipt, &[]);
    assert_eq!(code, Some(1), "untrusted: {text}");
    assert!(text.contains("untrusted-signer"), "{text}");
    let other = format!("{}/other.yml", workflow.rsplit_once('/').unwrap().0);
    let (code, text) = verify(receipt, &["--trust-identity", &other]);
    assert_eq!(code, Some(1), "other workflow: {text}");

    let original: Value =
        serde_json::from_str(&std::fs::read_to_string(repo.root.join(receipt)).unwrap()).unwrap();
    let write = |name: &str, v: &Value| {
        std::fs::write(repo.root.join(name), serde_json::to_string(v).unwrap()).unwrap();
        name.to_string()
    };
    // A different payload in the receipt's own envelope.
    let mut swapped = original.clone();
    {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        let payload = b64
            .decode(swapped["envelope"]["payload"].as_str().unwrap())
            .unwrap();
        let mut st: Value = serde_json::from_slice(&payload).unwrap();
        st["predicate"]["result"]["verdict"] = Value::String("refused".into());
        swapped["envelope"]["payload"] =
            Value::String(b64.encode(serde_json::to_vec(&st).unwrap()));
    }
    let (code, text) = verify(
        &write("swapped.json", &swapped),
        &["--trust-identity", workflow],
    );
    assert_eq!(code, Some(1), "swapped payload: {text}");
    // A damaged signature inside the bundle.
    let mut damaged = original.clone();
    let sig = damaged["signer"]["sigstoreBundle"]["dsseEnvelope"]["signatures"][0]["sig"]
        .as_str()
        .unwrap()
        .to_string();
    let flipped = if sig.starts_with('A') { "B" } else { "A" };
    damaged["signer"]["sigstoreBundle"]["dsseEnvelope"]["signatures"][0]["sig"] =
        Value::String(format!("{flipped}{}", &sig[1..]));
    let (code, text) = verify(
        &write("damaged.json", &damaged),
        &["--trust-identity", workflow],
    );
    assert_eq!(code, Some(1), "damaged bundle: {text}");
    println!("keyless checks passed for {workflow}");
}

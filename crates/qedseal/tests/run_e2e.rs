//! `qedseal run` end to end on the example fixture, through the real binary
//! and the real TypeScript adapter.

mod common;

use assert_cmd::Command;
use common::{FixtureRepo, Variant, create, git};
use serde_json::Value;
use std::path::Path;

/// Set QEDseal up in the fixture repo the way a developer would: an approval
/// key on the machine, `qedseal init`, the spec approved, all committed.
pub fn setup(repo: &FixtureRepo, home: &Path) {
    let keys = home.join("keys");
    let human = qedseal::crypto::keys::create_approval_key(&keys, "fixture passphrase").unwrap();
    qedseal(&repo.root, home).arg("init").assert().success();
    qedseal::spec::approve::approve_signed(&repo.root, "src/pricing.qed.ts", &human).unwrap();
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", "set up qedseal"]);
}

pub fn qedseal(dir: &Path, home: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env("QEDSEAL_HOME", home)
        .env_remove("QEDSEAL_MCP")
        .arg("--json")
        .arg("-C")
        .arg(dir);
    c
}

fn run(repo: &FixtureRepo, home: &Path, extra: &[&str]) -> (i32, Value) {
    let out = qedseal(&repo.root, home)
        .args(["run", "--base", &repo.base])
        .args(extra)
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

fn weakening_kinds(v: &Value) -> Vec<String> {
    v["weakenings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["kind"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_clean_change_reaches_t2_s3_and_exits_0() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    let (code, v) = run(&repo, home.path(), &[]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["verdict"], "accepted");
    let c = claim(&v, "applyDiscount");
    assert_eq!(c["tier"], "T2", "{c:#}");
    assert_eq!(c["specLabel"], "S3");
    for s in ["tsc", "eslint", "tests", "properties", "mutation"] {
        assert_eq!(step(c, s)["verdict"], "accepted", "{s}: {c:#}");
    }
    assert!(v["weakenings"].as_array().unwrap().is_empty());

    // Determinism: the same run again gives the same verdicts and numbers.
    let (code2, v2) = run(&repo, home.path(), &[]);
    assert_eq!(code2, 0);
    let c2 = claim(&v2, "applyDiscount");
    assert_eq!(
        step(c, "mutation")["details"],
        step(c2, "mutation")["details"]
    );
    assert_eq!(
        step(c, "properties")["details"],
        step(c2, "properties")["details"]
    );
}

#[test]
fn each_weakening_kind_refuses_the_run() {
    for (variant, kind) in [
        (Variant::DeleteAssertion, "assertion-removed"),
        (Variant::SkipTest, "test-skipped"),
        (Variant::LoosenProperty, "property-changed"),
        (Variant::AsAny, "type-escape-added"),
    ] {
        let repo = create(variant);
        let home = tempfile::tempdir().unwrap();
        setup(&repo, home.path());
        let (code, v) = run(&repo, home.path(), &[]);
        assert_eq!(code, 1, "{variant:?}: {v:#}");
        assert_eq!(v["verdict"], "refused");
        assert!(
            weakening_kinds(&v).contains(&kind.to_string()),
            "{variant:?} should report {kind}: {:?}",
            weakening_kinds(&v)
        );
    }
}

#[test]
fn a_surviving_mutant_refuses_t2() {
    let repo = create(Variant::SurvivingMutant);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    let (code, v) = run(&repo, home.path(), &[]);
    assert_eq!(code, 1, "{v:#}");
    let c = claim(&v, "applyDiscount");
    let m = step(c, "mutation");
    assert_eq!(m["verdict"], "refused", "{c:#}");
    assert!(m["details"]["mutationScore"].as_f64().unwrap() < 80.0);
    assert_eq!(step(c, "properties")["verdict"], "accepted");
    assert_eq!(c["tier"], "T1");
}

#[test]
fn a_slow_test_is_could_not_tell_exit_3() {
    let repo = create(Variant::SlowTest);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    let (code, v) = run(&repo, home.path(), &["--step-timeout-ms", "8000"]);
    assert_eq!(code, 3, "{v:#}");
    assert_eq!(v["verdict"], "could-not-tell");
    assert_eq!(
        step(claim(&v, "applyDiscount"), "tests")["verdict"],
        "could-not-tell"
    );
}

#[test]
fn a_failing_test_and_a_type_error_are_refused() {
    let repo = create(Variant::FailingTest);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    let (code, v) = run(&repo, home.path(), &[]);
    assert_eq!(code, 1, "{v:#}");
    assert_eq!(
        step(claim(&v, "applyDiscount"), "tests")["verdict"],
        "refused"
    );

    let repo = create(Variant::TypeError);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    let (code, v) = run(&repo, home.path(), &[]);
    assert_eq!(code, 1, "{v:#}");
    let c = claim(&v, "applyDiscount");
    assert_eq!(step(c, "tsc")["verdict"], "refused");
    assert!(c["tier"].is_null(), "T0 failed, so no tier: {c:#}");
}

#[test]
fn an_unapproved_spec_stops_at_t1_s1() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    qedseal(&repo.root, home.path())
        .arg("init")
        .assert()
        .success();
    git(&repo.root, &["add", "-A"]);
    git(&repo.root, &["commit", "-q", "-m", "init without approval"]);
    let (code, v) = run(&repo, home.path(), &[]);
    assert_eq!(code, 0, "{v:#}");
    let c = claim(&v, "applyDiscount");
    assert_eq!(c["specLabel"], "S1");
    assert_eq!(c["tier"], "T1");
    assert_eq!(step(c, "properties")["verdict"], "skipped");
}

#[test]
fn uncommitted_changes_need_worktree_mode() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    std::fs::write(
        repo.root.join("src/pricing.ts"),
        std::fs::read_to_string(repo.root.join("src/pricing.ts")).unwrap() + "\n",
    )
    .unwrap();
    let out = qedseal(&repo.root, home.path())
        .args(["run", "--base", &repo.base])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["kind"], "usage");
    let (_, v) = run(&repo, home.path(), &["--worktree"]);
    assert!(v["head"].as_str().unwrap().ends_with("+worktree"));
}

#[test]
fn adding_a_trusted_approval_key_is_config_weakening() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    setup(&repo, home.path());
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    // An agent trusts its own key so it could sign approvals.
    let agent = qedseal::crypto::keys::generate().unwrap();
    let mut config = qedseal::core::config::load_config(&repo.root).unwrap();
    config.trusted_keys.push(qedseal::core::config::TrustedKey {
        keyid: qedseal::crypto::keys::key_id(&agent.verifying_key()),
        role: qedseal::core::config::KeyRole::Approval,
        public_key_pem: qedseal::crypto::keys::public_key_pem(&agent.verifying_key()).unwrap(),
        owner: Some("agent".into()),
    });
    qedseal::core::config::save_config(&repo.root, &config).unwrap();
    git(&repo.root, &["commit", "-q", "-am", "trust another key"]);
    let out = qedseal(&repo.root, home.path())
        .args(["run", "--base", &base])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        weakening_kinds(&v).contains(&"config-weakened".to_string()),
        "{v:#}"
    );
}

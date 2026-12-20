//! Sigstore signing modes through the real binary. The keyless path itself
//! needs a CI OIDC token, so it runs in the `sigstore` CI job; here we check
//! how `--sign` chooses and fails, and that no token leaks.

mod common;

use assert_cmd::Command;
use common::{FixtureRepo, Variant, create, git};
use serde_json::Value;
use std::path::Path;

const OIDC_VARS: [&str; 2] = [
    "ACTIONS_ID_TOKEN_REQUEST_URL",
    "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
];
const FAKE_TOKEN: &str = "fake-request-token-6c1b9e";

fn qedseal(dir: &Path, home: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env("QEDSEAL_HOME", home)
        .env_remove("QEDSEAL_MCP")
        .env_remove("GITHUB_ACTIONS")
        .arg("--json")
        .arg("-C")
        .arg(dir);
    for v in OIDC_VARS {
        c.env_remove(v);
    }
    c
}

fn text(out: &std::process::Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Approved spec and a passing run, ready for `qedseal receipt`.
fn ran(repo: &FixtureRepo, home: &Path) {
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
    assert_eq!(run.status.code(), Some(0), "{}", text(&run));
}

#[test]
fn sign_modes_choose_and_fail_honestly() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    ran(&repo, home.path());

    // Explicit sigstore without an OIDC token: could-not-tell, with a next step.
    let out = qedseal(&repo.root, home.path())
        .args(["receipt", "--sign", "sigstore", "--out", "s.json"])
        .output()
        .unwrap();
    let t = text(&out);
    assert_eq!(out.status.code(), Some(3), "{t}");
    assert!(t.contains("signing-failed"), "{t}");
    assert!(t.contains("--sign local"), "{t}");
    assert!(!repo.root.join("s.json").exists());

    // auto outside CI: the local key.
    let out = qedseal(&repo.root, home.path())
        .args(["receipt", "--sign", "auto"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["signedWith"], "local-key");
    assert!(r.get("identity").is_none());

    // auto with an Actions OIDC endpoint: it picks Sigstore. The endpoint is
    // closed, so signing fails, and the request token appears nowhere.
    let out = qedseal(&repo.root, home.path())
        .env("ACTIONS_ID_TOKEN_REQUEST_URL", "http://127.0.0.1:9/token")
        .env("ACTIONS_ID_TOKEN_REQUEST_TOKEN", FAKE_TOKEN)
        .env("GITHUB_ACTIONS", "true")
        .args(["receipt", "--out", "a.json"])
        .output()
        .unwrap();
    let t = text(&out);
    assert_eq!(out.status.code(), Some(3), "{t}");
    assert!(t.contains("signing-failed"), "{t}");
    assert!(!t.contains(FAKE_TOKEN), "{t}");
    assert!(!repo.root.join("a.json").exists());
}

#[test]
fn doctor_reports_the_signing_mode() {
    let dir = tempfile::tempdir().unwrap();
    let out = qedseal(dir.path(), dir.path())
        .arg("doctor")
        .output()
        .unwrap();
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        r["signingMode"]
            .as_str()
            .unwrap()
            .contains("local Ed25519 key"),
        "{r}"
    );
}

#[test]
fn token_flow_picks_ambient_interactive_or_explains() {
    use qedseal::crypto::sigstore::{TokenFlow, choose_token_flow};
    // choose_token_flow(oidc, mcp, ci, terminal, oob)
    assert_eq!(
        choose_token_flow(true, false, true, false, false),
        TokenFlow::Ambient
    );
    assert_eq!(
        choose_token_flow(false, false, false, true, false),
        TokenFlow::Interactive { out_of_band: false }
    );
    assert_eq!(
        choose_token_flow(false, false, false, true, true),
        TokenFlow::Interactive { out_of_band: true }
    );
    for (mcp, ci, terminal, why) in [
        (true, false, true, "MCP"),
        (false, true, true, "id-token: write"),
        (false, false, false, "terminal"),
    ] {
        match choose_token_flow(false, mcp, ci, terminal, false) {
            TokenFlow::Unavailable(reason) => assert!(reason.contains(why), "{reason}"),
            other => {
                panic!("want unavailable for mcp={mcp} ci={ci} terminal={terminal}, got {other:?}")
            }
        }
    }
}

#[test]
fn sigstore_outside_ci_without_a_terminal_says_how_to_log_in() {
    let repo = create(Variant::Clean);
    let home = tempfile::tempdir().unwrap();
    ran(&repo, home.path());
    let out = qedseal(&repo.root, home.path())
        .env_remove("CI")
        .args(["receipt", "--sign", "sigstore", "--out", "s.json"])
        .output()
        .unwrap();
    let t = text(&out);
    assert_eq!(out.status.code(), Some(3), "{t}");
    assert!(t.contains("terminal"), "{t}");
    assert!(t.contains("browser"), "{t}");
}

//! `qedseal fetch` and `qedseal verify --repo`: get a published receipt and its
//! repository over git, then verify it like a local one.

use qedseal::core::config::{KeyRole, QedConfig, TrustedKey, save_config};
use qedseal::core::types::*;
use qedseal::crypto::keys;
use qedseal::receipt::{build_statement, sign_local, write_receipt};
use qedseal::registry::{RECEIPTS_BRANCH, publish_receipt};
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A "remote" repository with two published receipts, signed by a key its
/// config trusts. Returns (dir, older commit, newer commit).
fn published() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let key = keys::generate().unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    let mut c = QedConfig::typescript_default();
    c.trusted_keys.push(TrustedKey {
        keyid: keys::key_id(&key.verifying_key()),
        role: KeyRole::Receipt,
        public_key_pem: keys::public_key_pem(&key.verifying_key()).unwrap(),
        owner: None,
    });
    save_config(d, &c).unwrap();
    std::fs::write(d.join("a.ts"), "export function one() { return 1; }\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    let mut heads = Vec::new();
    for (i, at) in ["2026-12-20T10:00:00Z", "2026-12-20T11:00:00Z"]
        .iter()
        .enumerate()
    {
        std::fs::write(
            d.join("a.ts"),
            format!("export function one() {{ return {}; }}\n", i + 2),
        )
        .unwrap();
        git(d, &["commit", "-q", "-am", "change"]);
        let head = git(d, &["rev-parse", "HEAD"]);
        let result = RunResult {
            adapter: "typescript".into(),
            base: base.clone(),
            head: head.clone(),
            claims: vec![],
            weakenings: vec![],
            verdict: Verdict::Accepted,
            tools: vec![],
            settings: RunSettings::default(),
        };
        let st = build_statement(d, &result, at).unwrap();
        let out = d.join(".git").join(format!("{head}.json"));
        write_receipt(&out, &sign_local(&st, &key).unwrap()).unwrap();
        publish_receipt(d, &out, RECEIPTS_BRANCH).unwrap();
        heads.push(head);
    }
    (dir, heads[0].clone(), heads[1].clone())
}

fn qedseal(home: &Path, cwd: &Path, args: &[&str]) -> (i32, serde_json::Value) {
    let o = Command::new(env!("CARGO_BIN_EXE_qedseal"))
        .current_dir(cwd)
        .env("QEDSEAL_HOME", home)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    let v = serde_json::from_slice(&o.stdout).unwrap_or_else(|_| {
        panic!(
            "not JSON: {}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    });
    (o.status.code().unwrap_or(-1), v)
}

#[test]
fn verify_repo_fetches_a_published_receipt_and_checks_it() {
    let (remote, older, newer) = published();
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let url = remote.path().display().to_string();

    let (code, v) = qedseal(
        home.path(),
        elsewhere.path(),
        &["verify", "--no-rerun", "--repo", &url, &older],
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["commit"], older.as_str());
    assert_eq!(v["verdict"], "accepted");
    assert!(
        v["trustedBy"]
            .as_str()
            .unwrap()
            .contains("qedseal.config.json")
    );

    // `latest` is the newest index entry; a short commit prefix works too.
    let (code, v) = qedseal(
        home.path(),
        elsewhere.path(),
        &["verify", "--no-rerun", "--repo", &url, "latest"],
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["commit"], newer.as_str());
    let (code, v) = qedseal(
        home.path(),
        elsewhere.path(),
        &["verify", "--no-rerun", "--repo", &url, &older[..10]],
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["commit"], older.as_str());
}

#[test]
fn a_commit_that_is_not_published_lists_what_is() {
    let (remote, older, newer) = published();
    let home = tempfile::tempdir().unwrap();
    let url = remote.path().display().to_string();
    let (code, v) = qedseal(
        home.path(),
        home.path(),
        &["verify", "--no-rerun", "--repo", &url, &"0".repeat(40)],
    );
    assert_ne!(code, 0);
    let msg = v["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains(&newer[..12]) && msg.contains(&older[..12]),
        "{msg}"
    );
}

#[test]
fn a_repository_without_receipts_says_how_to_publish() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("x"), "x").unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "x"]);
    let home = tempfile::tempdir().unwrap();
    let (code, v) = qedseal(
        home.path(),
        home.path(),
        &["fetch", &dir.path().display().to_string()],
    );
    assert_ne!(code, 0);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("qedseal-receipts"),
        "{v}"
    );
}

#[test]
fn fetch_writes_the_receipt_and_reports_the_index_entry() {
    let (remote, _older, newer) = published();
    let home = tempfile::tempdir().unwrap();
    let url = remote.path().display().to_string();
    let (code, v) = qedseal(home.path(), home.path(), &["fetch", &url]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["commit"], newer.as_str());
    assert_eq!(v["entry"]["verdict"], "accepted");
    let file = v["receipt"].as_str().unwrap();
    let r: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(r["mediaType"], "application/vnd.qedseal.receipt.v0+json");
    // A second fetch reuses the clone.
    let (code, _) = qedseal(home.path(), home.path(), &["fetch", &url, "latest"]);
    assert_eq!(code, 0);
}

#[test]
fn repo_names_become_github_urls() {
    use qedseal::registry::fetch::repo_url;
    assert_eq!(
        repo_url("zeroonething/qedseal-demo").unwrap(),
        "https://github.com/zeroonething/qedseal-demo.git"
    );
    assert_eq!(
        repo_url("https://github.com/a/b.git").unwrap(),
        "https://github.com/a/b.git"
    );
    assert!(repo_url("not a repo").is_err());
    assert!(repo_url("--upload-pack=evil").is_err());
}

#[test]
fn mcp_fetch_receipt_returns_the_entry_and_a_signature_check() {
    let (remote, _older, newer) = published();
    let home = tempfile::tempdir().unwrap();
    // Only this test reads QEDSEAL_HOME in this process; the others pass it to a child.
    unsafe { std::env::set_var("QEDSEAL_HOME", home.path()) };
    let mcp = qedseal::mcp::server::QedMcp::new(home.path().to_path_buf());
    let mut args = serde_json::Map::new();
    args.insert(
        "repo".into(),
        serde_json::Value::String(remote.path().display().to_string()),
    );
    let v = mcp.call("qedseal_fetch_receipt", &args).unwrap();
    assert_eq!(v["fetched"]["commit"], newer.as_str());
    assert_eq!(v["verify"]["verdict"], "accepted", "{v}");
    assert!(v["verify"]["rerunVerdict"].is_null());
}

#[test]
fn a_relative_qedseal_home_works() {
    let (remote, older, _newer) = published();
    let cwd = tempfile::tempdir().unwrap();
    let url = remote.path().display().to_string();
    // QEDSEAL_HOME=home, relative to the directory qedseal runs in.
    let (code, v) = qedseal(
        Path::new("home"),
        cwd.path(),
        &["verify", "--no-rerun", "--repo", &url, &older],
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["verdict"], "accepted");
    assert!(cwd.path().join("home/repos").is_dir());
}

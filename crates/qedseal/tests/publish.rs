//! `qedseal publish`: receipts and their index on the orphan `qedseal-receipts`
//! branch, written with git plumbing so the working tree is never touched.

use qedseal::core::types::*;
use qedseal::crypto::keys;
use qedseal::receipt::{build_statement, sign_local, write_receipt};
use qedseal::registry::{INDEX_FILE, RECEIPTS_BRANCH, ReceiptIndex, publish_receipt};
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

fn commit(d: &Path, body: &str) -> String {
    std::fs::write(d.join("a.ts"), body).unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", body]);
    git(d, &["rev-parse", "HEAD"])
}

fn result(base: &str, head: &str, verdict: Verdict) -> RunResult {
    RunResult {
        adapter: "typescript".into(),
        base: base.into(),
        head: head.into(),
        claims: vec![Claim {
            function: FunctionRef {
                file: "a.ts".into(),
                name: "one".into(),
                start_line: 1,
                end_line: 1,
                source_hash: "00".into(),
            },
            spec: None,
            tier: Some(Tier::T1),
            spec_label: SpecLabel::S1,
            verdict,
            steps: vec![],
        }],
        weakenings: vec![],
        verdict,
        tools: vec![],
        settings: RunSettings::default(),
    }
}

/// Sign a receipt for `head` and write it outside the repository.
fn receipt(
    d: &Path,
    out: &Path,
    base: &str,
    head: &str,
    at: &str,
    v: Verdict,
) -> std::path::PathBuf {
    let key = keys::generate().unwrap();
    // A statement is built with HEAD at the commit it describes.
    let back = git(d, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(d, &["checkout", "-q", "--detach", head]);
    let st = build_statement(d, &result(base, head, v), at).unwrap();
    git(d, &["checkout", "-q", &back]);
    let r = sign_local(&st, &key).unwrap();
    let path = out.join(format!("{head}.json"));
    write_receipt(&path, &r).unwrap();
    path
}

fn index(d: &Path) -> serde_json::Value {
    serde_json::from_str(&git(
        d,
        &["show", &format!("{RECEIPTS_BRANCH}:{INDEX_FILE}")],
    ))
    .unwrap()
}

fn schema_errors(v: &serde_json::Value) -> Vec<String> {
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/schemas/receipt-index-v0.schema.json"
    ))
    .unwrap();
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    validator
        .iter_errors(v)
        .map(|e| format!("{e} at {}", e.instance_path()))
        .collect()
}

#[test]
fn publish_creates_the_branch_then_adds_newest_first_and_replaces_by_commit() {
    let repo = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, &["init", "-q", "-b", "main"]);
    let c0 = commit(d, "export function one() { return 0; }\n");
    let c1 = commit(d, "export function one() { return 1; }\n");
    let c2 = commit(d, "export function one() { return 2; }\n");
    let status_before = git(d, &["status", "--porcelain"]);

    // First publish: orphan branch with the receipt and an index of one.
    let r1 = receipt(
        d,
        out.path(),
        &c0,
        &c1,
        "2026-12-20T10:00:00Z",
        Verdict::Accepted,
    );
    let p = publish_receipt(d, &r1, RECEIPTS_BRANCH).unwrap();
    assert_eq!(p.commit, c1);
    assert_eq!(p.receipts, 1);
    assert_eq!(git(d, &["rev-list", "--count", RECEIPTS_BRANCH]), "1");
    assert_eq!(
        git(d, &["rev-list", "--max-parents=0", RECEIPTS_BRANCH]),
        git(d, &["rev-parse", RECEIPTS_BRANCH]),
        "the branch starts as an orphan"
    );
    let files = git(d, &["ls-tree", "-r", "--name-only", RECEIPTS_BRANCH]);
    assert_eq!(files, format!("index.json\nreceipts/{c1}.json"));
    assert_eq!(
        git(
            d,
            &["show", &format!("{RECEIPTS_BRANCH}:receipts/{c1}.json")]
        ),
        std::fs::read_to_string(&r1).unwrap().trim()
    );
    let i = index(d);
    assert!(schema_errors(&i).is_empty(), "{:#?}", schema_errors(&i));
    assert_eq!(i["receipts"][0]["commit"], c1.as_str());
    assert_eq!(i["receipts"][0]["claims"][0]["tier"], "T1");
    assert_eq!(i["receipts"][0]["claims"][0]["specLabel"], "S1");
    assert_eq!(i["receipts"][0]["signer"]["kind"], "local-key");

    // Second receipt goes first.
    let r2 = receipt(
        d,
        out.path(),
        &c1,
        &c2,
        "2026-12-20T11:00:00Z",
        Verdict::Refused,
    );
    let p = publish_receipt(d, &r2, RECEIPTS_BRANCH).unwrap();
    assert_eq!(p.receipts, 2);
    let i = index(d);
    assert!(schema_errors(&i).is_empty(), "{:#?}", schema_errors(&i));
    let commits: Vec<&str> = i["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["commit"].as_str().unwrap())
        .collect();
    assert_eq!(commits, [c2.as_str(), c1.as_str()]);
    assert_eq!(i["receipts"][0]["verdict"], "refused");

    // Same commit again: replaced, never duplicated.
    let r1b = receipt(
        d,
        out.path(),
        &c0,
        &c1,
        "2026-12-20T12:00:00Z",
        Verdict::Refused,
    );
    let p = publish_receipt(d, &r1b, RECEIPTS_BRANCH).unwrap();
    assert_eq!(p.receipts, 2);
    let parsed: ReceiptIndex = serde_json::from_value(index(d)).unwrap();
    assert_eq!(parsed.receipts.len(), 2);
    assert_eq!(parsed.receipts[0].commit, c1);
    assert_eq!(parsed.receipts[0].verdict, Verdict::Refused);
    assert_eq!(git(d, &["rev-list", "--count", RECEIPTS_BRANCH]), "3");

    // The checked-out branch and working tree are untouched.
    assert_eq!(git(d, &["rev-parse", "--abbrev-ref", "HEAD"]), "main");
    assert_eq!(git(d, &["status", "--porcelain"]), status_before);
}

#[test]
fn publishing_something_that_is_not_a_receipt_is_refused() {
    let repo = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, &["init", "-q", "-b", "main"]);
    commit(d, "x\n");
    let bad = d.join("bad.json");
    std::fs::write(&bad, "{\"hello\": 1}").unwrap();
    let e = publish_receipt(d, &bad, RECEIPTS_BRANCH).unwrap_err();
    assert_eq!(e.kind, qedseal::core::errors::ErrorKind::ReceiptInvalid);
    assert!(git(d, &["branch", "--list", RECEIPTS_BRANCH]).is_empty());
}

#[test]
fn the_schema_rejects_an_index_without_receipts() {
    assert!(
        !schema_errors(&serde_json::json!({"schema": "https://qedseal.dev/receipt-index/v0"}))
            .is_empty()
    );
}

#[test]
fn cli_publish_prints_json_with_the_next_step() {
    let repo = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, &["init", "-q", "-b", "main"]);
    let c0 = commit(d, "export function one() { return 0; }\n");
    let c1 = commit(d, "export function one() { return 1; }\n");
    let out = tempfile::tempdir().unwrap();
    let r = receipt(
        d,
        out.path(),
        &c0,
        &c1,
        "2026-12-20T10:00:00Z",
        Verdict::Accepted,
    );
    let o = Command::new(env!("CARGO_BIN_EXE_qedseal"))
        .current_dir(d)
        .args(["--json", "publish"])
        .arg(&r)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["commit"], c1.as_str());
    assert_eq!(v["branch"], "qedseal-receipts");
    assert_eq!(v["path"], format!("receipts/{c1}.json"));
    assert_eq!(v["next"], "git push origin qedseal-receipts");
}

#[test]
fn github_remotes_give_hosted_links_for_published_receipts() {
    use qedseal::registry::{github_slug, published_link, viewer_url};
    assert_eq!(
        github_slug("https://github.com/a/b.git").as_deref(),
        Some("a/b")
    );
    assert_eq!(
        github_slug("git@github.com:a/b.git").as_deref(),
        Some("a/b")
    );
    assert_eq!(github_slug("https://gitlab.com/a/b.git"), None);
    assert_eq!(
        viewer_url("a/b", Some("c")),
        "https://zeroonething.github.io/qedseal/#/a/b/c"
    );
    let repo = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, &["init", "-q", "-b", "main"]);
    let c0 = commit(d, "export function one() { return 0; }\n");
    let c1 = commit(d, "export function one() { return 1; }\n");
    git(
        d,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/shop.git",
        ],
    );
    assert_eq!(published_link(d, &c1), None, "not published yet");
    let r = receipt(
        d,
        out.path(),
        &c0,
        &c1,
        "2026-12-20T10:00:00Z",
        Verdict::Accepted,
    );
    publish_receipt(d, &r, RECEIPTS_BRANCH).unwrap();
    assert_eq!(
        published_link(d, &c1).as_deref(),
        Some(format!("https://zeroonething.github.io/qedseal/#/acme/shop/{c1}").as_str())
    );
}

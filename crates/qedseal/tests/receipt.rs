//! Receipts: build, sign, redact, and the signature and digest half of verify
//! (including tamper tests). The re-run half is in tests/verify.rs.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use qedseal::core::config::{KeyRole, QedConfig, TrustedKey, save_config};
use qedseal::core::errors::ErrorKind;
use qedseal::core::types::*;
use qedseal::crypto::keys;
use qedseal::receipt::verify::{VerifyOptions, verify_receipt};
use qedseal::receipt::{build_statement, read_receipt, redact, sign_local, write_receipt};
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
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

struct Repo {
    dir: tempfile::TempDir,
    base: String,
    head: String,
    key: ed25519_dalek::SigningKey,
}

/// A repo whose head trusts `key` as a receipt key and changes one function.
fn repo() -> Repo {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let key = keys::generate().unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("a.ts"), "export function one() { return 1; }\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    let mut c = QedConfig::typescript_default();
    c.trusted_keys.push(TrustedKey {
        keyid: keys::key_id(&key.verifying_key()),
        role: KeyRole::Receipt,
        public_key_pem: keys::public_key_pem(&key.verifying_key()).unwrap(),
        owner: None,
    });
    save_config(d, &c).unwrap();
    std::fs::write(d.join("a.ts"), "export function one() { return 2 - 1; }\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "head"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    Repo {
        dir,
        base,
        head,
        key,
    }
}

fn run_result(r: &Repo) -> RunResult {
    RunResult {
        adapter: "typescript".into(),
        base: r.base.clone(),
        head: r.head.clone(),
        claims: vec![Claim {
            function: FunctionRef {
                file: "a.ts".into(),
                name: "one".into(),
                start_line: 1,
                end_line: 1,
                source_hash: "00".repeat(32),
            },
            spec: None,
            tier: Some(Tier::T1),
            spec_label: SpecLabel::S0,
            verdict: Verdict::Accepted,
            steps: vec![StepResult {
                tier: Tier::T1,
                step: "tests".into(),
                verdict: Verdict::Accepted,
                summary: "ok, token=npm_abcdefghijklmnopqrstuvwxyz0123 leaked by a test".into(),
                details: Default::default(),
                command: None,
                duration_ms: None,
            }],
        }],
        weakenings: vec![],
        verdict: Verdict::Accepted,
        tools: vec![],
        settings: RunSettings::default(),
    }
}

fn no_rerun() -> VerifyOptions {
    VerifyOptions {
        rerun: false,
        ..Default::default()
    }
}

fn signed(
    r: &Repo,
    statement: &InTotoStatement,
    key: &ed25519_dalek::SigningKey,
) -> std::path::PathBuf {
    let path = r.dir.path().join(".qedseal/receipts/test.json");
    write_receipt(&path, &sign_local(statement, key).unwrap()).unwrap();
    path
}

#[test]
fn a_receipt_pins_the_commit_and_changed_files_and_verifies() {
    let r = repo();
    let st = build_statement(r.dir.path(), &run_result(&r), "2026-12-20T00:00:00Z").unwrap();
    let names: Vec<&str> = st.subject.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["git+commit", "a.ts", "qedseal.config.json"]);
    assert_eq!(st.subject[0].digest["gitCommit"], r.head);
    let path = signed(&r, &st, &r.key);
    let report = verify_receipt(r.dir.path(), &path, &no_rerun()).unwrap();
    assert_eq!(report.verdict, Verdict::Accepted);
    assert_eq!(report.subjects_checked, 2);
    assert!(report.trusted_by.contains("qedseal.config.json"));
}

#[test]
fn secrets_in_tool_output_are_redacted_before_signing() {
    let r = repo();
    let st = build_statement(r.dir.path(), &run_result(&r), "t").unwrap();
    let summary = &st.predicate.result.claims[0].steps[0].summary;
    assert!(!summary.contains("npm_abcdef"), "{summary}");
    assert!(summary.contains("[redacted]"));
    assert_eq!(
        redact("ghp_0123456789abcdefghijABCDEFGHIJ and AKIAABCDEFGHIJKLMNOP"),
        "[redacted] and [redacted]"
    );
    assert_eq!(redact("nothing secret here"), "nothing secret here");
}

#[test]
fn a_tampered_claim_fails_the_signature() {
    let r = repo();
    let st = build_statement(r.dir.path(), &run_result(&r), "t").unwrap();
    let path = signed(&r, &st, &r.key);
    let mut file = read_receipt(&path).unwrap();
    let mut forged = st.clone();
    forged.predicate.result.claims[0].tier = Some(Tier::T2);
    file.envelope.payload = B64.encode(serde_json::to_vec(&forged).unwrap());
    write_receipt(&path, &file).unwrap();
    let err = verify_receipt(r.dir.path(), &path, &no_rerun()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::SignatureInvalid);
    assert_eq!(err.kind.exit_code(), 1);
}

#[test]
fn a_tampered_signature_fails() {
    let r = repo();
    let st = build_statement(r.dir.path(), &run_result(&r), "t").unwrap();
    let path = signed(&r, &st, &r.key);
    let mut file = read_receipt(&path).unwrap();
    let mut sig = B64.decode(&file.envelope.signatures[0].sig).unwrap();
    sig[0] ^= 1;
    file.envelope.signatures[0].sig = B64.encode(sig);
    write_receipt(&path, &file).unwrap();
    assert_eq!(
        verify_receipt(r.dir.path(), &path, &no_rerun())
            .unwrap_err()
            .kind,
        ErrorKind::SignatureInvalid
    );
}

#[test]
fn a_wrong_subject_digest_fails_even_when_signed_by_a_trusted_key() {
    let r = repo();
    let mut st = build_statement(r.dir.path(), &run_result(&r), "t").unwrap();
    st.subject[1]
        .digest
        .insert("sha256".into(), "00".repeat(32));
    let path = signed(&r, &st, &r.key);
    let err = verify_receipt(r.dir.path(), &path, &no_rerun()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::DigestMismatch);
    assert_eq!(err.kind.exit_code(), 1);
}

#[test]
fn an_untrusted_signer_fails_unless_trusted_explicitly() {
    let r = repo();
    let st = build_statement(r.dir.path(), &run_result(&r), "t").unwrap();
    let stranger = keys::generate().unwrap();
    let path = signed(&r, &st, &stranger);
    assert_eq!(
        verify_receipt(r.dir.path(), &path, &no_rerun())
            .unwrap_err()
            .kind,
        ErrorKind::UntrustedSigner
    );
    let pem = r.dir.path().join("stranger.pem");
    std::fs::write(
        &pem,
        keys::public_key_pem(&stranger.verifying_key()).unwrap(),
    )
    .unwrap();
    let report = verify_receipt(
        r.dir.path(),
        &path,
        &VerifyOptions {
            rerun: false,
            trust_keys: vec![pem],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.verdict, Verdict::Accepted);
    assert!(report.trusted_by.contains("--trust-key"));
}

#[test]
fn receipts_are_refused_for_worktree_runs_and_dirty_trees() {
    let r = repo();
    let mut res = run_result(&r);
    res.head = format!("{}+worktree", r.head);
    assert_eq!(
        build_statement(r.dir.path(), &res, "t").unwrap_err().kind,
        ErrorKind::Usage
    );
    std::fs::write(
        r.dir.path().join("a.ts"),
        "export function one() { return 3; }\n",
    )
    .unwrap();
    assert_eq!(
        build_statement(r.dir.path(), &run_result(&r), "t")
            .unwrap_err()
            .kind,
        ErrorKind::Usage
    );
}

#[test]
fn a_receipt_for_a_commit_this_repo_lacks_is_a_clear_error() {
    let r = repo();
    let mut st = build_statement(r.dir.path(), &run_result(&r), "t").unwrap();
    st.subject[0]
        .digest
        .insert("gitCommit".into(), "1".repeat(40));
    let path = signed(&r, &st, &r.key);
    assert_eq!(
        verify_receipt(r.dir.path(), &path, &no_rerun())
            .unwrap_err()
            .kind,
        ErrorKind::GitRefNotFound
    );
}

#[test]
fn a_receipt_with_no_changed_files_still_binds_the_config_and_verifies() {
    let r = repo();
    // Base == head: nothing changed, as on a push compared with itself.
    let mut result = run_result(&r);
    result.base = r.head.clone();
    result.claims.clear();
    let st = build_statement(r.dir.path(), &result, "2026-12-20T00:00:00Z").unwrap();
    let names: Vec<&str> = st.subject.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["git+commit", "qedseal.config.json"]);
    assert!(st.subject[1].digest.contains_key("sha256"));
    let path = signed(&r, &st, &r.key);
    let report = verify_receipt(r.dir.path(), &path, &no_rerun()).unwrap();
    assert_eq!(report.verdict, Verdict::Accepted);
    assert_eq!(report.subjects_checked, 1);
}

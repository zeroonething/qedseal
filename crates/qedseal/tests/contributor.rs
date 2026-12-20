//! Contributor receipts on fork pull requests: finding the receipt a pull
//! request carries, staleness, verifying without trusting the contributor,
//! and rendering the comment from the bundle safely.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use qedseal::core::config::{QedConfig, save_config};
use qedseal::core::errors::ErrorKind;
use qedseal::core::types::*;
use qedseal::crypto::keys;
use qedseal::receipt::contributor::{ContributorStatus, check_contributor_receipt};
use qedseal::receipt::verify::{UNTRUSTED_CONTRIBUTOR, VerifyOptions, verify_receipt};
use qedseal::receipt::{build_statement, sign_local, write_receipt};
use qedseal::report::fork::{PR_BUNDLE_SCHEMA, PrBundle, fork_markdown, load_bundle};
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

fn result(base: &str, head: &str) -> RunResult {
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
                source_hash: "00".repeat(32),
            },
            spec: None,
            tier: Some(Tier::T1),
            spec_label: SpecLabel::S1,
            verdict: Verdict::Accepted,
            steps: vec![],
        }],
        weakenings: vec![],
        verdict: Verdict::Accepted,
        tools: vec![],
        settings: RunSettings::default(),
    }
}

struct Pr {
    dir: tempfile::TempDir,
    base: String,
    receipt_commit: String,
}

/// A base repository (its config trusts no receipt key), then a contributor's
/// change and the receipt they signed with their own key, committed after it.
fn pr_with_receipt(edit: impl FnOnce(&mut ReceiptFile)) -> Pr {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    save_config(d, &QedConfig::typescript_default()).unwrap();
    std::fs::write(d.join("a.ts"), "export function one() { return 1; }\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    std::fs::write(d.join("a.ts"), "export function one() { return 2 - 1; }\n").unwrap();
    git(d, &["commit", "-q", "-am", "contributor change"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    let st = build_statement(d, &result(&base, &head), "2026-12-20T10:00:00Z").unwrap();
    let mut r = sign_local(&st, &keys::generate().unwrap()).unwrap();
    edit(&mut r);
    write_receipt(&d.join(format!(".qedseal/receipts/{head}.json")), &r).unwrap();
    git(d, &["add", "-f", ".qedseal/receipts"]);
    git(d, &["commit", "-q", "-m", "QEDseal receipt"]);
    Pr {
        dir,
        base,
        receipt_commit: head,
    }
}

fn no_rerun() -> VerifyOptions {
    VerifyOptions {
        rerun: false,
        ..Default::default()
    }
}

#[test]
fn a_current_contributor_receipt_is_checked_and_its_signer_reported_untrusted() {
    let pr = pr_with_receipt(|_| {});
    let r = check_contributor_receipt(pr.dir.path(), &pr.base, "HEAD", &no_rerun()).unwrap();
    assert_eq!(r.status, ContributorStatus::Checked, "{r:?}");
    assert_eq!(r.commit.as_deref(), Some(pr.receipt_commit.as_str()));
    let v = r.verify.unwrap();
    assert!(!v.signer_trusted);
    assert_eq!(v.trusted_by, UNTRUSTED_CONTRIBUTOR);
    assert_eq!(v.verdict, Verdict::Accepted);
    assert_eq!(
        v.receipt,
        format!(".qedseal/receipts/{}.json", pr.receipt_commit)
    );

    // Without --contributor the same receipt is refused as untrusted, as before.
    let file = pr
        .dir
        .path()
        .join(format!(".qedseal/receipts/{}.json", pr.receipt_commit));
    let e = verify_receipt(pr.dir.path(), &file, &no_rerun()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::UntrustedSigner);
}

#[test]
fn a_receipt_followed_by_code_changes_is_stale_and_not_checked() {
    let pr = pr_with_receipt(|_| {});
    let d = pr.dir.path();
    std::fs::write(d.join("a.ts"), "export function one() { return 3; }\n").unwrap();
    git(d, &["commit", "-q", "-am", "more"]);
    let r = check_contributor_receipt(d, &pr.base, "HEAD", &no_rerun()).unwrap();
    assert_eq!(r.status, ContributorStatus::Stale);
    assert_eq!(r.changed_after, ["a.ts"]);
    assert!(r.verify.is_none());
}

#[test]
fn a_pull_request_without_a_receipt_says_so() {
    let pr = pr_with_receipt(|_| {});
    let d = pr.dir.path();
    // Compare from the receipt commit's child: the pull request adds nothing under receipts.
    let r = check_contributor_receipt(d, "HEAD", "HEAD", &no_rerun()).unwrap();
    assert_eq!(r.status, ContributorStatus::None);
}

#[test]
fn tampered_or_mismatched_contributor_receipts_are_invalid() {
    // One payload byte changed.
    let pr = pr_with_receipt(|r| {
        let mut p = B64.decode(&r.envelope.payload).unwrap();
        let i = p.len() / 2;
        p[i] ^= 1;
        r.envelope.payload = B64.encode(p);
    });
    let r = check_contributor_receipt(pr.dir.path(), &pr.base, "HEAD", &no_rerun()).unwrap();
    assert_eq!(r.status, ContributorStatus::Invalid, "{r:?}");

    // A public key that is not the key the keyid names.
    let other = keys::generate().unwrap();
    let pr = pr_with_receipt(|r| {
        r.signer.public_key_pem = Some(keys::public_key_pem(&other.verifying_key()).unwrap());
    });
    let r = check_contributor_receipt(pr.dir.path(), &pr.base, "HEAD", &no_rerun()).unwrap();
    assert_eq!(r.status, ContributorStatus::Invalid);
    assert!(r.problem.unwrap().contains("keyid"));
}

#[test]
fn cli_contributor_mode_needs_a_base_and_reports_json() {
    let pr = pr_with_receipt(|_| {});
    let bin = env!("CARGO_BIN_EXE_qedseal");
    let o = Command::new(bin)
        .current_dir(pr.dir.path())
        .args(["--json", "verify", "--contributor", "--no-rerun"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let o = Command::new(bin)
        .current_dir(pr.dir.path())
        .args([
            "--json",
            "verify",
            "--contributor",
            "--no-rerun",
            "--base",
            &pr.base,
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["status"], "checked");
    assert_eq!(v["verify"]["signerTrusted"], false);
}

fn bundle(pr: u64, head: &str) -> PrBundle {
    let mut run = result(&"b".repeat(40), head);
    run.claims[0].function.name =
        "<img src=x onerror=alert(1)>[click](https://evil.example)".into();
    run.claims[0].verdict = Verdict::Refused;
    run.claims[0].steps.push(StepResult {
        tier: Tier::T1,
        step: "tests".into(),
        verdict: Verdict::Refused,
        summary: "boom <script>alert(1)</script> ![x](https://evil.example/p.png) **bold** `code`"
            .into(),
        details: Default::default(),
        command: None,
        duration_ms: None,
    });
    run.weakenings.push(WeakeningFinding {
        kind: WeakeningKind::AssertionRemoved,
        file: "t`est.ts".into(),
        line: 3,
        message: "removed [link](https://evil.example) <b>assert</b>".into(),
    });
    PrBundle {
        schema: PR_BUNDLE_SCHEMA.into(),
        pr,
        head_sha: head.into(),
        run,
        contributor: serde_json::from_value(serde_json::json!({ "status": "none" })).unwrap(),
    }
}

#[test]
fn the_fork_comment_escapes_everything_from_the_bundle() {
    let head = "a".repeat(40);
    let md = fork_markdown(&bundle(7, &head));
    // Code spans render their content literally; check everything else.
    let outside: String = md
        .split('`')
        .enumerate()
        .filter(|(i, _)| i % 2 == 0)
        .map(|(_, part)| part)
        .collect();
    assert_eq!(
        md.matches('`').count() % 2,
        0,
        "unbalanced code spans:\n{md}"
    );
    for bad in [
        "<img",
        "<script",
        "<b>",
        "](https://evil.example",
        "![x]",
        "**bold**",
    ] {
        assert!(!outside.contains(bad), "{bad} rendered as markup:\n{md}");
    }
    assert!(md.contains("&lt;script&gt;"), "{md}");
    assert!(md.contains("No contributor receipt"), "{md}");
    assert!(md.starts_with("<!-- qedseal-report -->"));
    assert!(!md.to_lowercase().contains(" verified"), "{md}");
}

#[test]
fn a_bundle_for_another_pull_request_or_head_is_refused() {
    let head = "a".repeat(40);
    let text = serde_json::to_string(&bundle(7, &head)).unwrap();
    assert!(load_bundle(&text, 7, &head).is_ok());
    let e = load_bundle(&text, 8, &head).unwrap_err();
    assert!(e.message.contains("refused"), "{}", e.message);
    assert!(load_bundle(&text, 7, &"c".repeat(40)).is_err());
    assert!(load_bundle("{\"schema\": \"nope\"}", 7, &head).is_err());

    // The CLI exits 2 and writes nothing for a mismatch.
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("b.json");
    std::fs::write(&f, &text).unwrap();
    let out = dir.path().join("c.md");
    let o = Command::new(env!("CARGO_BIN_EXE_qedseal"))
        .args(["--json", "comment", "--from"])
        .arg(&f)
        .args(["--pr", "8", "--head-sha", &head, "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(!out.exists());
    let o = Command::new(env!("CARGO_BIN_EXE_qedseal"))
        .args(["--json", "comment", "--from"])
        .arg(&f)
        .args(["--pr", "7", "--head-sha", &head, "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0));
    assert!(
        std::fs::read_to_string(&out)
            .unwrap()
            .contains("pull request from a fork")
    );
}

#[cfg(unix)]
#[test]
fn the_action_writes_a_bundle_the_comment_command_accepts() {
    let pr = pr_with_receipt(|_| {});
    let d = pr.dir.path();
    let head = git(d, &["rev-parse", "HEAD"]);
    // The CI run of the ladder on the pull request head.
    let cache = d.join(".qedseal/cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        cache.join("last-run.json"),
        serde_json::to_string(&result(&pr.base, &head)).unwrap(),
    )
    .unwrap();
    let out = tempfile::tempdir().unwrap();
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_qedseal")).parent().unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/action/contributor.sh");
    let o = Command::new("bash")
        .arg(&script)
        .arg(&pr.base)
        .arg(out.path())
        .current_dir(d)
        .env(
            "PATH",
            format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap()),
        )
        .env("PR_NUMBER", "12")
        .env("PR_HEAD_SHA", &head)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let bundle_path = String::from_utf8_lossy(&o.stdout).trim().to_string();
    let b: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&bundle_path).unwrap()).unwrap();
    assert_eq!(b["pr"], 12);
    assert_eq!(b["headSha"], head.as_str());
    assert_eq!(b["contributor"]["status"], "checked", "{b}");
    assert_eq!(b["contributor"]["verify"]["signerTrusted"], false);
    let md = out.path().join("c.md");
    let o = Command::new(env!("CARGO_BIN_EXE_qedseal"))
        .args([
            "--json",
            "comment",
            "--from",
            &bundle_path,
            "--pr",
            "12",
            "--head-sha",
            &head,
            "--out",
        ])
        .arg(&md)
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains("does not trust the signer"), "{text}");
    assert!(text.contains("Contributor receipt"), "{text}");
}

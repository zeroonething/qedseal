//! `qedseal report`: Markdown and JSON renderings of a run or a receipt, for a
//! pull request comment and a job summary. Every claim carries its tier and
//! spec label; the word "verified" never appears.

use assert_cmd::Command;
use qedseal::core::types::*;
use qedseal::crypto::keys;
use qedseal::receipt::{build_statement, sign_local, write_receipt};
use qedseal::report::markdown::{
    MARKER, ReceiptInfo, badge_label, badge_url, shields_escape, summary, to_markdown,
};
use serde_json::{Value, json};
use std::path::Path;

fn function(name: &str, file: &str, line: u32) -> FunctionRef {
    FunctionRef {
        file: file.into(),
        name: name.into(),
        start_line: line,
        end_line: line + 4,
        source_hash: "ab".repeat(32),
    }
}

fn step(tier: Tier, name: &str, verdict: Verdict, summary: &str) -> StepResult {
    StepResult {
        tier,
        step: name.into(),
        verdict,
        summary: summary.into(),
        details: Default::default(),
        command: None,
        duration_ms: None,
    }
}

fn claim(name: &str, tier: Option<Tier>, spec: SpecLabel, verdict: Verdict) -> Claim {
    Claim {
        function: function(name, "src/pricing.ts", 3),
        spec: None,
        tier,
        spec_label: spec,
        verdict,
        steps: vec![step(Tier::T0, "tsc", Verdict::Accepted, "types pass")],
    }
}

fn result(claims: Vec<Claim>, verdict: Verdict) -> RunResult {
    RunResult {
        adapter: "typescript".into(),
        base: "a".repeat(40),
        head: "b".repeat(40),
        claims,
        weakenings: vec![],
        verdict,
        tools: vec![],
        settings: RunSettings::default(),
    }
}

/// Two claims and two weakenings, one refused step with a summary that uses
/// the forbidden word.
fn rich() -> RunResult {
    let mut refused = claim(
        "applyDiscount",
        Some(Tier::T1),
        SpecLabel::S3,
        Verdict::Refused,
    );
    refused.function = function("applyDiscount", "src/pricing.ts", 3);
    refused.steps = vec![
        step(Tier::T0, "tsc", Verdict::Accepted, "types pass"),
        step(Tier::T1, "tests", Verdict::Accepted, "12 tests pass"),
        step(
            Tier::T2,
            "mutation",
            Verdict::Refused,
            "2 mutants survived | score 70 (properties Verified, not enough)",
        ),
    ];
    let mut ok = claim("clamp", Some(Tier::T2), SpecLabel::S2, Verdict::Accepted);
    ok.function = function("clamp", "src/math.ts", 20);
    let mut r = result(vec![refused, ok], Verdict::Refused);
    r.weakenings = vec![
        WeakeningFinding {
            kind: WeakeningKind::TestSkipped,
            file: "src/pricing.test.ts".into(),
            line: 12,
            message: "test 'clamps' is now skipped".into(),
        },
        WeakeningFinding {
            kind: WeakeningKind::ConfigWeakened,
            file: "qedseal.config.json".into(),
            line: 1,
            message: "mutation threshold lowered from 80 to 50".into(),
        },
    ];
    r
}

fn local_signer() -> ReceiptSigner {
    ReceiptSigner {
        kind: SignerKind::LocalKey,
        keyid: "SHA256:abc123".into(),
        public_key_pem: None,
        sigstore_bundle: None,
        identity: None,
        issuer: None,
    }
}

fn sigstore_signer(log_index: Value) -> ReceiptSigner {
    ReceiptSigner {
        kind: SignerKind::Sigstore,
        keyid: "sigstore".into(),
        public_key_pem: None,
        sigstore_bundle: Some(json!({
            "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
            "verificationMaterial": { "tlogEntries": [ { "logIndex": log_index, "kindVersion": { "kind": "dsse" } } ] }
        })),
        identity: Some(
            "https://github.com/acme/shop/.github/workflows/qedseal.yml@refs/heads/main".into(),
        ),
        issuer: Some("https://token.actions.githubusercontent.com".into()),
    }
}

fn no_verified_word(s: &str) {
    assert!(
        !s.to_lowercase().contains("verified"),
        "output says 'verified':\n{s}"
    );
}

// ---------------------------------------------------------------------------
// Badge
// ---------------------------------------------------------------------------

#[test]
fn badge_label_takes_the_weakest_tier_and_the_weakest_spec_label() {
    let r = result(
        vec![
            claim("a", Some(Tier::T2), SpecLabel::S1, Verdict::Accepted),
            claim("b", Some(Tier::T1), SpecLabel::S3, Verdict::Accepted),
        ],
        Verdict::Accepted,
    );
    assert_eq!(badge_label(&r), "T1/S1 accepted");
}

#[test]
fn a_claim_with_no_tier_makes_the_badge_say_so() {
    let r = result(
        vec![
            claim("a", Some(Tier::T2), SpecLabel::S3, Verdict::Accepted),
            claim("b", None, SpecLabel::S0, Verdict::CouldNotTell),
        ],
        Verdict::CouldNotTell,
    );
    assert_eq!(badge_label(&r), "--/S0 could-not-tell");
    assert_eq!(
        badge_url(&r),
        "https://img.shields.io/badge/QEDseal-----%2FS0%20could--not--tell-yellow"
    );
}

#[test]
fn no_claims_badge() {
    let r = result(vec![], Verdict::Accepted);
    assert_eq!(badge_label(&r), "no claims accepted");
    assert_eq!(
        badge_url(&r),
        "https://img.shields.io/badge/QEDseal-no%20claims%20accepted-brightgreen"
    );
}

#[test]
fn shields_escaping_doubles_dashes_and_underscores_then_percent_encodes() {
    assert_eq!(shields_escape("a_b-c d/e"), "a__b--c%20d%2Fe");
    assert_eq!(shields_escape("T2/S3 accepted"), "T2%2FS3%20accepted");
}

#[test]
fn badge_colours_follow_the_verdict() {
    let colour = |v: Verdict| {
        let r = result(vec![claim("a", Some(Tier::T2), SpecLabel::S3, v)], v);
        badge_url(&r).rsplit('-').next().unwrap().to_string()
    };
    assert_eq!(colour(Verdict::Accepted), "brightgreen");
    assert_eq!(colour(Verdict::Refused), "red");
    assert_eq!(colour(Verdict::CouldNotTell), "yellow");
    assert_eq!(colour(Verdict::Skipped), "lightgrey");
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

#[test]
fn markdown_starts_with_the_sticky_marker_then_the_badge() {
    let md = to_markdown(&rich(), None);
    let mut lines = md.lines();
    assert_eq!(lines.next(), Some(MARKER));
    assert_eq!(MARKER, "<!-- qedseal-report -->");
    assert_eq!(
        lines.next(),
        Some(
            "![QEDseal: T1/S2 refused](https://img.shields.io/badge/QEDseal-T1%2FS2%20refused-red)"
        )
    );
}

#[test]
fn markdown_heading_names_verdict_commit_and_base() {
    let md = to_markdown(&rich(), None);
    let heading = md.lines().find(|l| l.starts_with('#')).unwrap();
    assert!(heading.contains("refused"), "{heading}");
    assert!(heading.contains("T1/S2"), "{heading}");
    assert!(heading.contains(&"b".repeat(12)), "{heading}");
    assert!(!heading.contains(&"b".repeat(13)), "{heading}");
    assert!(heading.contains(&"a".repeat(12)), "{heading}");
}

#[test]
fn markdown_has_one_table_row_per_claim_with_tier_and_spec() {
    let md = to_markdown(&rich(), None);
    let rows: Vec<&str> = md.lines().filter(|l| l.starts_with("| `")).collect();
    assert_eq!(rows.len(), 2, "{md}");
    assert!(rows[0].contains("`applyDiscount`"));
    assert!(rows[0].contains("`src/pricing.ts:3`"));
    assert!(rows[0].contains("T1/S3"));
    assert!(rows[0].contains("refused"));
    assert!(rows[0].contains("mutation"), "note shows the failing step");
    assert!(
        rows[0].contains("2 mutants survived \\| score 70"),
        "pipes escaped: {}",
        rows[0]
    );
    assert!(rows[1].contains("`clamp`"));
    assert!(rows[1].contains("`src/math.ts:20`"));
    assert!(rows[1].contains("T2/S2"));
    assert!(rows[1].contains("accepted"));
    // Every row has exactly the five cells of the header.
    for row in &rows {
        let unescaped = row.replace("\\|", "");
        assert_eq!(unescaped.matches('|').count(), 6, "{row}");
    }
}

#[test]
fn a_claim_without_a_tier_shows_dashes() {
    let r = result(
        vec![claim("a", None, SpecLabel::S0, Verdict::Refused)],
        Verdict::Refused,
    );
    let md = to_markdown(&r, None);
    assert!(md.contains("--/S0"), "{md}");
}

#[test]
fn markdown_lists_weakening_with_kind_and_location() {
    let md = to_markdown(&rich(), None);
    assert!(md.contains("Evidence weakening"), "{md}");
    assert!(md.contains("test-skipped"));
    assert!(md.contains("`src/pricing.test.ts:12`"));
    assert!(md.contains("test 'clamps' is now skipped"));
    assert!(md.contains("config-weakened"));
    assert!(md.contains("`qedseal.config.json:1`"));
}

#[test]
fn no_weakening_section_without_findings() {
    let r = result(
        vec![claim("a", Some(Tier::T2), SpecLabel::S3, Verdict::Accepted)],
        Verdict::Accepted,
    );
    assert!(!to_markdown(&r, None).contains("Evidence weakening"));
}

#[test]
fn the_word_verified_never_appears() {
    for md in [
        to_markdown(&rich(), None),
        to_markdown(
            &rich(),
            Some(&ReceiptInfo {
                path: ".qedseal/receipts/x.json".into(),
                signer: sigstore_signer(json!(7)),
            }),
        ),
        to_markdown(&result(vec![], Verdict::Accepted), None),
    ] {
        no_verified_word(&md);
    }
    no_verified_word(&serde_json::to_string(&summary(&rich(), None)).unwrap());
}

#[test]
fn last_run_footer_points_at_run_and_receipt() {
    let md = to_markdown(&rich(), None);
    assert!(md.contains("qedseal run"), "{md}");
    assert!(md.contains("qedseal receipt"), "{md}");
    assert!(!md.contains("Signer"), "no signer for a last run: {md}");
}

#[test]
fn receipt_footer_points_at_verify_and_legend_explains_labels() {
    let md = to_markdown(
        &rich(),
        Some(&ReceiptInfo {
            path: ".qedseal/receipts/x.json".into(),
            signer: local_signer(),
        }),
    );
    assert!(
        md.contains("qedseal verify .qedseal/receipts/x.json"),
        "{md}"
    );
    for needle in ["T0", "T1", "T2", "S0", "S1", "S2", "S3", "mutation", "lint"] {
        assert!(md.contains(needle), "legend lacks {needle}: {md}");
    }
}

#[test]
fn local_key_signer_shows_its_keyid() {
    let md = to_markdown(
        &rich(),
        Some(&ReceiptInfo {
            path: "r.json".into(),
            signer: local_signer(),
        }),
    );
    assert!(md.contains("local key `SHA256:abc123`"), "{md}");
}

#[test]
fn sigstore_signer_shows_identity_and_rekor_link() {
    for index in [json!("123456"), json!(123456)] {
        let md = to_markdown(
            &rich(),
            Some(&ReceiptInfo {
                path: "r.json".into(),
                signer: sigstore_signer(index),
            }),
        );
        assert!(
            md.contains("Sigstore keyless, identity `https://github.com/acme/shop/.github/workflows/qedseal.yml@refs/heads/main`"),
            "{md}"
        );
        assert!(
            md.contains("https://search.sigstore.dev/?logIndex=123456"),
            "{md}"
        );
    }
}

#[test]
fn sigstore_signer_without_a_log_entry_has_no_rekor_link() {
    let mut s = sigstore_signer(json!(1));
    s.sigstore_bundle = Some(json!({}));
    let md = to_markdown(
        &rich(),
        Some(&ReceiptInfo {
            path: "r.json".into(),
            signer: s,
        }),
    );
    assert!(md.contains("Sigstore keyless"));
    assert!(!md.contains("search.sigstore.dev"));
}

#[test]
fn json_summary_has_verdict_badge_claims_weakening_and_signer() {
    let s = serde_json::to_value(summary(
        &rich(),
        Some(&ReceiptInfo {
            path: "r.json".into(),
            signer: sigstore_signer(json!("42")),
        }),
    ))
    .unwrap();
    assert_eq!(s["verdict"], "refused");
    assert_eq!(s["badgeLabel"], "T1/S2 refused");
    assert_eq!(
        s["badgeUrl"],
        "https://img.shields.io/badge/QEDseal-T1%2FS2%20refused-red"
    );
    assert_eq!(s["claims"].as_array().unwrap().len(), 2);
    assert_eq!(s["claims"][0]["label"], "T1/S3");
    assert_eq!(s["claims"][0]["function"], "applyDiscount");
    assert_eq!(s["weakenings"], 2);
    assert_eq!(s["signer"]["kind"], "sigstore");
    assert_eq!(
        s["signer"]["rekorUrl"],
        "https://search.sigstore.dev/?logIndex=42"
    );
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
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

/// A repo with a base and a head commit that changes `a.ts`.
fn repo() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("a.ts"), "export function one() { return 1; }\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    std::fs::write(d.join("a.ts"), "export function one() { return 2 - 1; }\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "head"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    (dir, base, head)
}

fn repo_result(base: &str, head: &str) -> RunResult {
    let mut c = claim("one", Some(Tier::T1), SpecLabel::S0, Verdict::Accepted);
    c.function = function("one", "a.ts", 1);
    let mut r = result(vec![c], Verdict::Accepted);
    r.base = base.into();
    r.head = head.into();
    r
}

/// Write a signed receipt for the repo's head; returns its repo-relative path.
fn write_signed_receipt(root: &Path, base: &str, head: &str) -> &'static str {
    let statement =
        build_statement(root, &repo_result(base, head), "2026-12-20T00:00:00Z").unwrap();
    let key = keys::generate().unwrap();
    let rel = ".qedseal/receipts/head.json";
    write_receipt(&root.join(rel), &sign_local(&statement, &key).unwrap()).unwrap();
    rel
}

fn qedseal(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env_remove("QEDSEAL_MCP").arg("-C").arg(dir);
    c
}

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn report_without_a_run_is_a_usage_error() {
    let (dir, _, _) = repo();
    let out = qedseal(dir.path())
        .args(["--json", "report"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["kind"], "usage");
    assert_eq!(v["error"]["next"], "qedseal run");
}

#[test]
fn report_renders_the_last_run_as_markdown() {
    let (dir, base, head) = repo();
    let last = dir.path().join(".qedseal/cache/last-run.json");
    std::fs::create_dir_all(last.parent().unwrap()).unwrap();
    std::fs::write(
        &last,
        serde_json::to_string(&repo_result(&base, &head)).unwrap(),
    )
    .unwrap();
    let out = qedseal(dir.path()).arg("report").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let md = stdout(&out);
    assert!(md.starts_with(MARKER), "{md}");
    assert!(md.contains("T1/S0"), "{md}");
    assert!(md.contains("qedseal receipt"), "{md}");
    no_verified_word(&md);
}

#[test]
fn report_renders_a_receipt_as_markdown_on_stdout() {
    let (dir, base, head) = repo();
    let rel = write_signed_receipt(dir.path(), &base, &head);
    let out = qedseal(dir.path()).args(["report", rel]).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let md = stdout(&out);
    assert!(md.starts_with(MARKER), "{md}");
    assert!(md.contains("| `one` |"), "{md}");
    assert!(md.contains("T1/S0"), "{md}");
    assert!(md.contains("local key `"), "{md}");
    assert!(md.contains(&format!("qedseal verify {rel}")), "{md}");
    assert!(md.contains(&head[..12]), "{md}");
    no_verified_word(&md);
}

#[test]
fn report_out_writes_the_file_and_reports_it() {
    let (dir, base, head) = repo();
    let rel = write_signed_receipt(dir.path(), &base, &head);
    let out = qedseal(dir.path())
        .args([
            "--json",
            "report",
            rel,
            "--format",
            "markdown",
            "--out",
            "comment.md",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["verdict"], "accepted");
    assert_eq!(
        v["badgeUrl"],
        "https://img.shields.io/badge/QEDseal-T1%2FS0%20accepted-brightgreen"
    );
    let written = std::fs::read_to_string(dir.path().join("comment.md")).unwrap();
    assert!(written.starts_with(MARKER));
    assert!(v["out"].as_str().unwrap().ends_with("comment.md"));
}

#[test]
fn report_format_json_parses() {
    let (dir, base, head) = repo();
    let rel = write_signed_receipt(dir.path(), &base, &head);
    let out = qedseal(dir.path())
        .args(["report", rel, "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["verdict"], "accepted");
    assert_eq!(v["badgeLabel"], "T1/S0 accepted");
    assert_eq!(v["claims"][0]["function"], "one");
    assert_eq!(v["weakenings"], 0);
    assert_eq!(v["signer"]["kind"], "local-key");
    assert_eq!(v["receipt"], rel);
}

#[test]
fn report_on_a_missing_receipt_is_an_error() {
    let (dir, _, _) = repo();
    let out = qedseal(dir.path())
        .args(["--json", "report", "nope.json"])
        .output()
        .unwrap();
    assert_ne!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["kind"], "receipt-invalid");
}

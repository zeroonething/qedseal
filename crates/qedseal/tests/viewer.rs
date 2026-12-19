use qedseal::core::types::*;
use qedseal::viewer::page::render;
use std::collections::BTreeMap;
use std::io::{Read, Write};

fn statement() -> InTotoStatement {
    let claim = |name: &str, tier: Option<Tier>, label: SpecLabel, verdict: Verdict| Claim {
        function: FunctionRef {
            file: "src/pricing.ts".into(),
            name: name.into(),
            start_line: 1,
            end_line: 9,
            source_hash: "00".repeat(32),
        },
        spec: None,
        tier,
        spec_label: label,
        verdict,
        steps: vec![StepResult {
            tier: Tier::T1,
            step: "tests".into(),
            verdict,
            summary: "<script>alert('x')</script> verified by vitest".into(),
            details: BTreeMap::from([("mutationScore".to_string(), serde_json::json!(91.5))]),
            command: None,
            duration_ms: None,
        }],
    };
    InTotoStatement {
        type_: IN_TOTO_STATEMENT_TYPE.into(),
        subject: vec![],
        predicate_type: RECEIPT_PREDICATE_TYPE.into(),
        predicate: ReceiptPredicate {
            qedseal_version: "0.1.0".into(),
            created_at: "2026-12-20T00:00:00Z".into(),
            result: RunResult {
                adapter: "typescript".into(),
                base: "a".repeat(40),
                head: "b".repeat(40),
                claims: vec![
                    claim(
                        "applyDiscount",
                        Some(Tier::T2),
                        SpecLabel::S3,
                        Verdict::Accepted,
                    ),
                    claim("clamp", Some(Tier::T1), SpecLabel::S1, Verdict::Accepted),
                    claim("totalWithTax", None, SpecLabel::S0, Verdict::Refused),
                ],
                weakenings: vec![WeakeningFinding {
                    kind: WeakeningKind::TestSkipped,
                    file: "src/pricing.test.ts".into(),
                    line: 4,
                    message: "now skipped".into(),
                }],
                verdict: Verdict::Refused,
                tools: vec![ToolVersion {
                    name: "qedseal".into(),
                    version: "0.1.0".into(),
                }],
                settings: RunSettings::default(),
            },
        },
    }
}

#[test]
fn every_claim_shows_its_tier_and_spec_label() {
    let page = render("r.json", &statement(), "ed25519:abc", "valid.", false);
    for pair in ["T2/S3", "T1/S1", "none/S0"] {
        assert!(page.contains(pair), "missing {pair}");
    }
    assert!(
        page.contains("approved properties hold on generated inputs"),
        "tier meaning shown"
    );
    assert!(
        page.contains("spec approved and signed by a human"),
        "label meaning shown"
    );
}

#[test]
fn the_page_never_says_verified_on_its_own() {
    // Tool output may contain the word; the page's own text must not use it.
    let mut st = statement();
    for c in &mut st.predicate.result.claims {
        for s in &mut c.steps {
            s.summary = "ok".into();
        }
    }
    let page = render("r.json", &st, "ed25519:abc", "valid.", true);
    assert!(
        !page.to_lowercase().contains("verified"),
        "the page must not claim 'verified'"
    );
}

#[test]
fn tool_output_is_escaped() {
    let page = render("r.json", &statement(), "ed25519:abc", "valid.", false);
    assert!(!page.contains("<script>alert"));
    assert!(page.contains("&lt;script&gt;"));
}

#[test]
fn the_server_serves_the_page_on_localhost() {
    // A receipt that does not verify still renders, with a clear warning.
    let dir = tempfile::tempdir().unwrap();
    std::process::Command::new("git")
        .current_dir(dir.path())
        .args(["init", "-q"])
        .status()
        .unwrap();
    let st = statement();
    let key = qedseal::crypto::keys::generate().unwrap();
    let path = dir.path().join("r.json");
    qedseal::receipt::write_receipt(&path, &qedseal::receipt::sign_local(&st, &key).unwrap())
        .unwrap();
    let viewer = qedseal::viewer::Viewer::bind(dir.path(), &path, 0).unwrap();
    let url = viewer.url.clone();
    assert!(url.starts_with("http://127.0.0.1:"));
    let handle = std::thread::spawn(move || viewer.serve(Some(1)));
    let addr = url.trim_start_matches("http://").trim_end_matches('/');
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut body = String::new();
    s.read_to_string(&mut body).unwrap();
    handle.join().unwrap();
    assert!(
        body.starts_with("HTTP/1.1 200"),
        "{}",
        &body[..80.min(body.len())]
    );
    assert!(body.contains("T2/S3"));
    assert!(
        body.contains("NOT VALID"),
        "an unverifiable receipt is flagged"
    );
}

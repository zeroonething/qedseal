use qedseal::core::config::{KeyRole, QedConfig, TrustedKey};
use qedseal::core::errors::ErrorKind;
use qedseal::core::types::SpecLabel;
use qedseal::crypto::keys;
use qedseal::spec::approve::{
    approve_reviewed, approve_signed, current_hash, ensure_interactive, load_approvals,
};
use qedseal::spec::draft::draft;
use qedseal::spec::label::label;
use qedseal::spec::{parse_spec, source_path_for, spec_for_source, spec_path_for};
use std::path::Path;

const SPEC: &str = r#"import fc from "fast-check";
import { defineSpec } from "@qedseal/typescript";
import { applyDiscount, clamp } from "./pricing.js";

export default defineSpec(
  {
    applyDiscount: {
      "never negative": fc.property(fc.nat(), fc.integer({ min: 0, max: 100 }), (p, d) => applyDiscount(p, d) >= 0),
      'never above price': fc.property(fc.nat(), fc.integer({ min: 0, max: 100 }), (p, d) => applyDiscount(p, d) <= p),
    },
    clamp: {
      "stays in range": fc.property(fc.integer(), (x) => clamp(x, 0, 10) >= 0 && clamp(x, 0, 10) <= 10),
    },
  },
  { numRuns: 1_000 },
);
"#;

fn label_of(root: &Path, config: &QedConfig, file: &str) -> SpecLabel {
    let hash = current_hash(root, file).ok();
    label(
        config,
        &load_approvals(root).unwrap(),
        file,
        hash.as_deref(),
    )
}

fn config_trusting(key: &ed25519_dalek::SigningKey) -> QedConfig {
    let mut c = QedConfig::typescript_default();
    c.trusted_keys.push(TrustedKey {
        keyid: keys::key_id(&key.verifying_key()),
        role: KeyRole::Approval,
        public_key_pem: keys::public_key_pem(&key.verifying_key()).unwrap(),
        owner: Some("dev".into()),
    });
    c
}

#[test]
fn paths_map_between_source_and_spec() {
    assert_eq!(spec_path_for("src/pricing.ts"), "src/pricing.qed.ts");
    assert_eq!(spec_path_for("lib/a.tsx"), "lib/a.qed.tsx");
    assert_eq!(source_path_for("src/pricing.qed.ts"), "src/pricing.ts");
}

#[test]
fn parses_functions_properties_and_run_count() {
    let s = parse_spec("src/pricing.qed.ts", SPEC).unwrap();
    assert_eq!(
        s.functions.keys().collect::<Vec<_>>(),
        ["applyDiscount", "clamp"]
    );
    let names: Vec<&str> = s.functions["applyDiscount"]
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["never negative", "never above price"]);
    assert!(s.functions["clamp"][0].text.starts_with("fc.property("));
    assert_eq!(s.num_runs, Some(1000));
    assert_eq!(s.hash.len(), 64);
}

#[test]
fn rejects_a_file_without_define_spec() {
    let err = parse_spec("x.qed.ts", "export const x = 1;").unwrap_err();
    assert_eq!(err.kind, ErrorKind::SpecInvalid);
}

#[test]
fn labels_move_s0_s1_s3_and_back_to_s1_on_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let human = keys::generate().unwrap();
    let config = config_trusting(&human);
    let file = "src/pricing.qed.ts";

    assert_eq!(label_of(root, &config, file), SpecLabel::S0, "no spec yet");

    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join(file), SPEC).unwrap();
    assert_eq!(
        label_of(root, &config, file),
        SpecLabel::S1,
        "written, not approved"
    );

    approve_signed(root, file, &human).unwrap();
    assert_eq!(
        label_of(root, &config, file),
        SpecLabel::S3,
        "approved and signed by a trusted key"
    );

    std::fs::write(root.join(file), SPEC.replace(">= 0", ">= -1")).unwrap();
    assert_eq!(
        label_of(root, &config, file),
        SpecLabel::S1,
        "edited after approval"
    );

    approve_reviewed(root, file).unwrap();
    assert_eq!(
        label_of(root, &config, file),
        SpecLabel::S2,
        "reviewed without a signature"
    );
}

#[test]
fn a_signature_by_an_untrusted_key_is_not_s3() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let human = keys::generate().unwrap();
    let agent = keys::generate().unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/pricing.qed.ts"), SPEC).unwrap();
    approve_signed(root, "src/pricing.qed.ts", &agent).unwrap();
    assert_eq!(
        label_of(root, &config_trusting(&human), "src/pricing.qed.ts"),
        SpecLabel::S1
    );
}

#[test]
fn a_forged_approval_record_is_not_s3() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let human = keys::generate().unwrap();
    let config = config_trusting(&human);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/pricing.qed.ts"), SPEC).unwrap();
    approve_signed(root, "src/pricing.qed.ts", &human).unwrap();
    // An agent edits the spec and rewrites the recorded hash to match.
    let edited = SPEC.replace(">= 0", ">= -1");
    std::fs::write(root.join("src/pricing.qed.ts"), &edited).unwrap();
    let path = root.join(".qedseal/approvals.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let old_hash = load_approvals(root).unwrap().approvals[0].spec_hash.clone();
    let new_hash = current_hash(root, "src/pricing.qed.ts").unwrap();
    std::fs::write(&path, text.replace(&old_hash, &new_hash)).unwrap();
    assert_eq!(
        label_of(root, &config, "src/pricing.qed.ts"),
        SpecLabel::S1,
        "the signature covers the old hash"
    );
}

#[test]
fn approval_refuses_without_a_terminal_and_under_mcp() {
    // The test harness has no TTY on stdin.
    assert_eq!(
        ensure_interactive().unwrap_err().kind,
        ErrorKind::ApprovalRequiresTty
    );
    // SAFETY: test-only env mutation.
    unsafe { std::env::set_var("QEDSEAL_MCP", "1") };
    let err = ensure_interactive().unwrap_err();
    unsafe { std::env::remove_var("QEDSEAL_MCP") };
    assert_eq!(err.kind, ErrorKind::ApprovalRequiresTty);
    assert!(err.message.contains("MCP"));
}

#[test]
fn draft_creates_then_extends_a_spec_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let d = draft(root, "src/pricing.ts", "applyDiscount").unwrap();
    assert!(d.created_file);
    assert_eq!(d.spec_file, "src/pricing.qed.ts");
    let s = spec_for_source(root, "src/pricing.ts").unwrap().unwrap();
    assert_eq!(s.functions.keys().collect::<Vec<_>>(), ["applyDiscount"]);
    assert!(
        s.functions["applyDiscount"][0]
            .text
            .contains("throw new Error"),
        "an unfilled draft must fail"
    );

    let d2 = draft(root, "src/pricing.ts", "clamp").unwrap();
    assert!(!d2.created_file);
    let s = spec_for_source(root, "src/pricing.ts").unwrap().unwrap();
    assert_eq!(
        s.functions.keys().collect::<Vec<_>>(),
        ["applyDiscount", "clamp"]
    );

    let d3 = draft(root, "src/pricing.ts", "clamp").unwrap();
    assert!(d3.next.contains("already"));
}

#[test]
fn draft_extends_a_spec_whatever_its_formatting() {
    // The shape of the example fixture: defineSpec( and { on separate lines, plus options.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/pricing.qed.ts"), SPEC).unwrap();
    let d = draft(root, "src/pricing.ts", "bulkDiscount").unwrap();
    assert!(!d.created_file);
    let s = spec_for_source(root, "src/pricing.ts").unwrap().unwrap();
    assert_eq!(
        s.functions.keys().collect::<Vec<_>>(),
        ["applyDiscount", "bulkDiscount", "clamp"]
    );
    assert_eq!(s.num_runs, Some(1000), "the options argument is untouched");
}

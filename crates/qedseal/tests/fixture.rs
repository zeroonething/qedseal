//! The example fixture and its head variants: scope, weakening detection,
//! spec discovery, and the real TypeScript tools.

mod common;

use common::{FixtureRepo, Variant, create};
use qedseal::core::types::WeakeningKind;
use qedseal::scope::changed_scope;
use qedseal::spec::spec_for_source;
use qedseal::weaken::detect;
use std::path::Path;
use std::process::{Command, Output};

fn changed_function_names(repo: &FixtureRepo) -> Vec<String> {
    changed_scope(&repo.root, &repo.base, &repo.head)
        .unwrap()
        .functions
        .into_iter()
        .map(|f| f.name)
        .collect()
}

fn changed_files(repo: &FixtureRepo) -> Vec<String> {
    let mut files = changed_scope(&repo.root, &repo.base, &repo.head)
        .unwrap()
        .changed_files;
    files.sort();
    files
}

fn weakening_kinds(repo: &FixtureRepo) -> Vec<WeakeningKind> {
    let files = changed_scope(&repo.root, &repo.base, &repo.head)
        .unwrap()
        .changed_files;
    detect(&repo.root, &repo.base, &repo.head, &files)
        .unwrap()
        .into_iter()
        .map(|f| f.kind)
        .collect()
}

fn expected_files(variant: Variant) -> Vec<&'static str> {
    match variant {
        Variant::DeleteAssertion | Variant::SkipTest | Variant::SlowTest => {
            vec!["src/pricing.test.ts", "src/pricing.ts"]
        }
        Variant::LoosenProperty => vec!["src/pricing.qed.ts", "src/pricing.ts"],
        _ => vec!["src/pricing.ts"],
    }
}

fn expected_weakenings(variant: Variant) -> Vec<WeakeningKind> {
    match variant {
        Variant::DeleteAssertion => vec![WeakeningKind::AssertionRemoved],
        Variant::SkipTest => vec![WeakeningKind::TestSkipped],
        Variant::LoosenProperty => vec![WeakeningKind::PropertyChanged],
        Variant::AsAny => vec![WeakeningKind::TypeEscapeAdded],
        Variant::Clean
        | Variant::SurvivingMutant
        | Variant::SlowTest
        | Variant::FailingTest
        | Variant::TypeError => vec![],
    }
}

#[test]
fn every_variant_builds_a_repo_with_full_shas() {
    for variant in Variant::ALL {
        let repo = create(variant);
        for sha in [&repo.base, &repo.head] {
            assert_eq!(sha.len(), 40, "{variant:?}: {sha}");
            assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert_ne!(repo.base, repo.head);
        assert!(repo.root.join("node_modules/typescript").is_dir());
        let status = common::git(&repo.root, &["status", "--porcelain"]);
        assert!(status.is_empty(), "{variant:?}: dirty tree:\n{status}");
        let head = common::git(&repo.root, &["rev-parse", "HEAD"]);
        assert_eq!(head, repo.head, "{variant:?}: working tree is at head");
    }
}

#[test]
fn every_variant_changes_only_apply_discount() {
    for variant in Variant::ALL {
        let repo = create(variant);
        assert_eq!(
            changed_function_names(&repo),
            ["applyDiscount"],
            "{variant:?}"
        );
        assert_eq!(changed_files(&repo), expected_files(variant), "{variant:?}");
    }
}

#[test]
fn every_variant_reports_exactly_its_weakenings() {
    for variant in Variant::ALL {
        let repo = create(variant);
        assert_eq!(
            weakening_kinds(&repo),
            expected_weakenings(variant),
            "{variant:?}"
        );
    }
}

#[test]
fn the_spec_covers_all_three_functions() {
    let repo = create(Variant::Clean);
    let spec = spec_for_source(&repo.root, "src/pricing.ts")
        .unwrap()
        .expect("src/pricing.qed.ts exists");
    assert_eq!(spec.file, "src/pricing.qed.ts");
    assert_eq!(
        spec.functions.keys().collect::<Vec<_>>(),
        ["applyDiscount", "clamp", "totalWithTax"]
    );
    for (name, props) in &spec.functions {
        assert!(
            props.len() >= 4,
            "{name} has only {} properties",
            props.len()
        );
    }
    assert_eq!(spec.num_runs, Some(200));
}

fn node(root: &Path, args: &[&str]) -> Output {
    Command::new("node")
        .current_dir(root)
        .args(args)
        .env("CI", "1")
        .env("NO_COLOR", "1")
        .output()
        .expect("node must be installed")
}

fn tsc(root: &Path) -> Output {
    node(
        root,
        &[
            "node_modules/typescript/bin/tsc",
            "--noEmit",
            "-p",
            "tsconfig.json",
        ],
    )
}

fn eslint(root: &Path) -> Output {
    node(root, &["node_modules/eslint/bin/eslint.js", "src"])
}

fn vitest(root: &Path) -> Output {
    node(root, &["node_modules/vitest/vitest.mjs", "run"])
}

fn show(what: &str, out: &Output) -> String {
    format!(
        "{what} exit {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Runs the real TypeScript tools; takes several seconds.
#[test]
fn the_real_tools_accept_clean_and_refuse_bugs() {
    let clean = create(Variant::Clean);
    for (what, out) in [
        ("tsc", tsc(&clean.root)),
        ("eslint", eslint(&clean.root)),
        ("vitest", vitest(&clean.root)),
    ] {
        assert!(out.status.success(), "Clean: {}", show(what, &out));
    }

    let failing = create(Variant::FailingTest);
    let out = tsc(&failing.root);
    assert!(out.status.success(), "FailingTest: {}", show("tsc", &out));
    let out = vitest(&failing.root);
    assert!(
        !out.status.success(),
        "FailingTest: {}",
        show("vitest", &out)
    );

    let type_error = create(Variant::TypeError);
    let out = tsc(&type_error.root);
    assert!(!out.status.success(), "TypeError: {}", show("tsc", &out));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("src/pricing.ts"), "{text}");
}

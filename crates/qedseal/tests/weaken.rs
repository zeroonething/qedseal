//! Evidence-weakening detection: every rule, positive and negative, plus a
//! `detect` run over a throwaway git repository.

use qedseal::core::types::{WeakeningFinding, WeakeningKind};
use qedseal::weaken::{compare_file, detect, mutation_score_lowered};
use std::path::Path;
use std::process::Command;

use WeakeningKind::*;

fn cmp(path: &str, base: Option<&str>, head: Option<&str>) -> Vec<WeakeningFinding> {
    compare_file(path, base, head).expect("compare_file must not fail")
}

fn kinds(path: &str, base: &str, head: &str) -> Vec<WeakeningKind> {
    cmp(path, Some(base), Some(head))
        .into_iter()
        .map(|f| f.kind)
        .collect()
}

const TEST_BASE: &str = r#"import { describe, it, expect } from "vitest";
import { applyDiscount } from "./discount";

describe("applyDiscount", () => {
  it("never negative", () => {
    const result = applyDiscount(10, 20);
    expect(result).toBe(0);
    expect(result >= 0).toEqual(true);
  });

  it("applies percent", () => {
    expect(applyDiscount(100, 10)).toEqual(90);
  });
});
"#;

// ---------- negative cases ----------

#[test]
fn unchanged_test_file_has_no_findings() {
    assert!(cmp("src/discount.test.ts", Some(TEST_BASE), Some(TEST_BASE)).is_empty());
}

#[test]
fn renamed_variable_has_no_findings() {
    let head = TEST_BASE.replace("result", "discounted");
    assert!(kinds("src/discount.test.ts", TEST_BASE, &head).is_empty());

    let src_base =
        "export function f(x: unknown) {\n  const value = x as any;\n  return value;\n}\n";
    let src_head = src_base.replace("value", "v");
    assert!(kinds("src/f.ts", src_base, &src_head).is_empty());
}

#[test]
fn added_test_has_no_findings() {
    let head = TEST_BASE.replace(
        "  it(\"applies percent\"",
        "  it(\"brand new\", () => {\n    expect(1).toBe(1);\n  });\n\n  it(\"applies percent\"",
    );
    assert!(kinds("src/discount.test.ts", TEST_BASE, &head).is_empty());
}

#[test]
fn non_ts_files_are_ignored() {
    assert!(cmp("README.md", Some("expect(x).toBe(1)"), None).is_empty());
    assert!(cmp("notes.txt", Some("a"), Some("x as any")).is_empty());
}

#[test]
fn new_source_file_without_escapes_has_no_findings() {
    assert!(cmp("src/new.ts", None, Some("export const a = 1;\n")).is_empty());
}

#[test]
fn syntax_errors_do_not_fail_the_run() {
    let broken = "describe(\"x\", () => {\n  it(\"a\", () => {\n    expect(1).toBe(1)\n  \n";
    let out = compare_file("src/x.test.ts", Some(broken), Some("}}}} ((( as any")).unwrap();
    // Whatever it finds, it must not error.
    let _ = out;
}

// ---------- test files ----------

#[test]
fn deleted_test_file_is_reported() {
    let f = cmp("src/discount.test.ts", Some(TEST_BASE), None);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].kind, TestFileDeleted);
    assert_eq!(f[0].file, "src/discount.test.ts");
}

#[test]
fn removed_test_is_reported() {
    let head = TEST_BASE.replace(
        "  it(\"never negative\", () => {\n    const result = applyDiscount(10, 20);\n    expect(result).toBe(0);\n    expect(result >= 0).toEqual(true);\n  });\n",
        "",
    );
    let f = cmp("src/discount.test.ts", Some(TEST_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, TestRemoved);
    assert!(
        f[0].message.contains("applyDiscount > never negative"),
        "{}",
        f[0].message
    );
}

#[test]
fn it_skip_is_reported_with_message_and_line() {
    let head = TEST_BASE.replace("it(\"never negative\"", "it.skip(\"never negative\"");
    let f = cmp("src/discount.test.ts", Some(TEST_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, TestSkipped);
    assert_eq!(f[0].line, 5);
    assert_eq!(
        f[0].message,
        "test 'applyDiscount > never negative' is now skipped (it.skip)"
    );
}

#[test]
fn xit_xtest_and_todo_are_skips() {
    for (from, to) in [
        ("it(\"never negative\"", "xit(\"never negative\""),
        ("it(\"never negative\"", "xtest(\"never negative\""),
        ("it(\"never negative\"", "test.skip(\"never negative\""),
    ] {
        let head = TEST_BASE.replace(from, to);
        assert_eq!(
            kinds("a.test.ts", TEST_BASE, &head),
            vec![TestSkipped],
            "{to}"
        );
    }
    let head = TEST_BASE.replace(
        "  it(\"applies percent\", () => {\n    expect(applyDiscount(100, 10)).toEqual(90);\n  });\n",
        "  it.todo(\"applies percent\");\n",
    );
    let f = cmp("a.test.ts", Some(TEST_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, TestSkipped);
    assert!(f[0].message.contains("it.todo"), "{}", f[0].message);
}

#[test]
fn describe_skip_skips_every_test_inside() {
    for to in [
        "describe.skip(\"applyDiscount\"",
        "xdescribe(\"applyDiscount\"",
    ] {
        let head = TEST_BASE.replace("describe(\"applyDiscount\"", to);
        assert_eq!(
            kinds("a.test.ts", TEST_BASE, &head),
            vec![TestSkipped, TestSkipped],
            "{to}"
        );
    }
}

#[test]
fn new_only_is_reported_at_its_line() {
    let head = TEST_BASE.replace("it(\"applies percent\"", "it.only(\"applies percent\"");
    let f = cmp("a.test.ts", Some(TEST_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, TestSkipped);
    assert_eq!(f[0].line, 11);
    assert!(f[0].message.contains(".only"), "{}", f[0].message);
    // An existing .only is not new.
    assert!(kinds("a.test.ts", &head, &head).is_empty());
}

#[test]
fn new_skip_if_and_run_if_are_skips() {
    for to in [
        "it.skipIf(process.env.CI)(\"never negative\"",
        "it.runIf(false)(\"never negative\"",
    ] {
        let head = TEST_BASE.replace("it(\"never negative\"", to);
        assert_eq!(
            kinds("a.test.ts", TEST_BASE, &head),
            vec![TestSkipped],
            "{to}"
        );
    }
}

#[test]
fn removed_assertion_is_reported() {
    let head = TEST_BASE.replace("    expect(result >= 0).toEqual(true);\n", "");
    let f = cmp("a.test.ts", Some(TEST_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, AssertionRemoved);
    assert!(f[0].message.contains("never negative"), "{}", f[0].message);
}

#[test]
fn removed_resolves_and_soft_assertions_are_counted() {
    let base = "it(\"a\", async () => {\n  await expect(p).resolves.toBe(1);\n  expect.soft(x).toBe(2);\n  expect(y).toBe(3);\n});\n";
    let head1 = base.replace("  await expect(p).resolves.toBe(1);\n", "");
    assert_eq!(kinds("a.test.ts", base, &head1), vec![AssertionRemoved]);
    let head2 = base.replace("  expect.soft(x).toBe(2);\n", "");
    assert_eq!(kinds("a.test.ts", base, &head2), vec![AssertionRemoved]);
}

#[test]
fn loosened_matchers_are_reported() {
    let cases = [
        ("expect(v).toEqual({ a: 1 });", "expect(v).toBeDefined();"),
        ("expect(v).toBe(3);", "expect(v).toBeTruthy();"),
        ("expect(fn).toThrow(\"bad\");", "expect(fn).toThrow();"),
        ("expect(fn).toThrow(\"bad\");", "expect(fn).not.toThrow();"),
        (
            "expect(m).toHaveBeenCalledWith(1, 2);",
            "expect(m).toHaveBeenCalled();",
        ),
        (
            "expect(m).toHaveBeenCalledWith(1, 2);",
            "expect(m).toHaveBeenCalledWith(expect.anything(), 2);",
        ),
        (
            "expect(v).toHaveLength(2);",
            "expect(v).not.toBeUndefined();",
        ),
        (
            "expect(v).toMatch(/x/);",
            "expect(v).toBeTypeOf(\"string\");",
        ),
        ("expect(v).toBe(3);", "expect(v).not.toBe(3);"),
        ("assert.equal(v, 3);", "assert.ok(v);"),
    ];
    for (from, to) in cases {
        let base = format!("it(\"a\", () => {{\n  {from}\n}});\n");
        let head = format!("it(\"a\", () => {{\n  {to}\n}});\n");
        let f = cmp("a.test.ts", Some(&base), Some(&head));
        assert_eq!(f.len(), 1, "{from} -> {to}: {f:?}");
        assert_eq!(f[0].kind, AssertionLoosened, "{from} -> {to}");
        assert_eq!(f[0].line, 2);
    }
}

#[test]
fn strong_to_strong_matcher_is_not_loosened() {
    let base = "it(\"a\", () => {\n  expect(v).toBe(3);\n  expect(w).toBeDefined();\n});\n";
    let head = "it(\"a\", () => {\n  expect(v).toStrictEqual(3);\n  expect(w).toBeTruthy();\n});\n";
    assert!(kinds("a.test.ts", base, head).is_empty());
}

#[test]
fn removed_assert_call_is_counted() {
    let base = "test(\"a\", () => {\n  assert.equal(a, 1);\n  assert(b);\n});\n";
    let head = "test(\"a\", () => {\n  assert.equal(a, 1);\n});\n";
    assert_eq!(kinds("a.test.ts", base, head), vec![AssertionRemoved]);
}

// ---------- spec files ----------

const SPEC_BASE: &str = r#"import fc from "fast-check";
import { defineSpec } from "qedseal";
import { applyDiscount, total } from "./discount";

export default defineSpec(
  {
    applyDiscount: {
      "never negative": fc.property(fc.nat(), fc.nat(), (p, d) => applyDiscount(p, d) >= 0),
      "never above price": fc.property(fc.nat(), fc.nat(), (p, d) => applyDiscount(p, d) <= p),
    },
    total: {
      "sums items": fc.property(fc.array(fc.nat()), (xs) => total(xs) === xs.reduce((a, b) => a + b, 0)),
    },
  },
  { numRuns: 200 },
);
"#;

#[test]
fn unchanged_and_whitespace_only_spec_has_no_findings() {
    assert!(kinds("src/discount.qed.ts", SPEC_BASE, SPEC_BASE).is_empty());
    let head = SPEC_BASE.replace(
        "(p, d) => applyDiscount(p, d) >= 0",
        "(p, d) =>\n        applyDiscount(p, d)   >= 0",
    );
    assert!(kinds("src/discount.qed.ts", SPEC_BASE, &head).is_empty());
}

#[test]
fn deleted_spec_is_reported() {
    let f = cmp("src/discount.qed.ts", Some(SPEC_BASE), None);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].kind, SpecDeleted);
}

#[test]
fn removed_property_is_reported() {
    let head = SPEC_BASE.replace(
        "      \"never above price\": fc.property(fc.nat(), fc.nat(), (p, d) => applyDiscount(p, d) <= p),\n",
        "",
    );
    let f = cmp("src/discount.qed.ts", Some(SPEC_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, PropertyRemoved);
    assert!(
        f[0].message.contains("never above price"),
        "{}",
        f[0].message
    );
}

#[test]
fn removed_function_reports_one_finding_per_property() {
    let head = SPEC_BASE.replace(
        "    applyDiscount: {\n      \"never negative\": fc.property(fc.nat(), fc.nat(), (p, d) => applyDiscount(p, d) >= 0),\n      \"never above price\": fc.property(fc.nat(), fc.nat(), (p, d) => applyDiscount(p, d) <= p),\n    },\n",
        "",
    );
    assert_eq!(
        kinds("src/discount.qed.ts", SPEC_BASE, &head),
        vec![PropertyRemoved, PropertyRemoved]
    );
}

#[test]
fn changed_property_is_reported() {
    let head = SPEC_BASE.replace("applyDiscount(p, d) >= 0", "applyDiscount(p, d) >= -1000");
    let f = cmp("src/discount.qed.ts", Some(SPEC_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, PropertyChanged);
    assert_eq!(f[0].line, 8);
    assert!(
        f[0].message.contains("applyDiscount > never negative"),
        "{}",
        f[0].message
    );
}

#[test]
fn lowered_or_removed_num_runs_is_reported() {
    let lowered = SPEC_BASE.replace("numRuns: 200", "numRuns: 10");
    assert_eq!(
        kinds("a.qed.ts", SPEC_BASE, &lowered),
        vec![RunCountLowered]
    );
    let removed = SPEC_BASE.replace("{ numRuns: 200 }", "{}");
    assert_eq!(
        kinds("a.qed.ts", SPEC_BASE, &removed),
        vec![RunCountLowered]
    );
    let raised = SPEC_BASE.replace("numRuns: 200", "numRuns: 1_000");
    assert!(kinds("a.qed.ts", SPEC_BASE, &raised).is_empty());
}

#[test]
fn lowered_num_runs_in_fc_assert_is_reported() {
    let base = "it(\"p\", () => {\n  fc.assert(fc.property(fc.nat(), (n) => n >= 0), { numRuns: 500 });\n});\n";
    let head = base.replace("500", "5");
    assert_eq!(kinds("a.test.ts", base, &head), vec![RunCountLowered]);
}

// ---------- type escapes and lint disables ----------

#[test]
fn added_as_any_is_reported() {
    let base = "export function f(x: unknown): number {\n  return Number(x);\n}\n";
    let head = "export function f(x: unknown): number {\n  return (x as any).n;\n}\n";
    let f = cmp("src/f.ts", Some(base), Some(head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, TypeEscapeAdded);
    assert_eq!(f[0].line, 2);
    assert!(f[0].message.contains("as any"), "{}", f[0].message);
}

#[test]
fn added_as_unknown_as_is_reported() {
    let base = "const a: Foo = make();\n";
    let head = "const a: Foo = make() as unknown as Foo;\n";
    assert_eq!(kinds("src/a.ts", base, head), vec![TypeEscapeAdded]);
}

#[test]
fn one_finding_per_excess_escape() {
    let base = "const a = x as any;\n";
    let head = "const a = x as any;\nconst b = y as any;\nconst c = z as any;\n";
    let f = cmp("src/a.ts", Some(base), Some(head));
    assert_eq!(
        f.iter().map(|f| f.line).collect::<Vec<_>>(),
        vec![2, 3],
        "{f:?}"
    );
    assert!(f.iter().all(|f| f.kind == TypeEscapeAdded));
}

#[test]
fn added_ts_directives_are_reported() {
    for c in ["// @ts-ignore", "// @ts-expect-error", "/* @ts-nocheck */"] {
        let base = "const a: number = 1;\n";
        let head = format!("{c}\nconst a: number = 1;\n");
        assert_eq!(kinds("src/a.ts", base, &head), vec![TypeEscapeAdded], "{c}");
    }
}

#[test]
fn added_eslint_disable_is_reported() {
    let base = "const a = 1;\n";
    let head = "// eslint-disable-next-line no-console\nconst a = 1;\n";
    let f = cmp("src/a.tsx", Some(base), Some(head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, LintDisableAdded);
    assert_eq!(f[0].line, 1);
}

#[test]
fn escapes_in_new_test_file_are_reported() {
    let head = "it(\"a\", () => {\n  expect(f(1 as any)).toBe(1);\n});\n";
    assert_eq!(kinds_new("a.test.ts", head), vec![TypeEscapeAdded]);
}

fn kinds_new(path: &str, head: &str) -> Vec<WeakeningKind> {
    cmp(path, None, Some(head))
        .into_iter()
        .map(|f| f.kind)
        .collect()
}

#[test]
fn findings_are_sorted_and_deduplicated() {
    let base = "it(\"a\", () => {\n  expect(v).toBe(1);\n});\nit(\"b\", () => {\n  expect(v).toBe(1);\n});\n";
    let head = "// eslint-disable\nit.skip(\"a\", () => {\n  expect(v as any).toBe(1);\n});\n";
    let f = cmp("a.test.ts", Some(base), Some(head));
    let lines: Vec<u32> = f.iter().map(|f| f.line).collect();
    let mut sorted = lines.clone();
    sorted.sort();
    assert_eq!(lines, sorted, "{f:?}");
    let mut dedup = f.clone();
    dedup.dedup();
    assert_eq!(dedup, f);
    let ks: Vec<_> = f.iter().map(|f| f.kind).collect();
    assert!(ks.contains(&LintDisableAdded));
    assert!(ks.contains(&TestSkipped));
    assert!(ks.contains(&TestRemoved));
    assert!(ks.contains(&TypeEscapeAdded));
}

// ---------- mutation score ----------

#[test]
fn mutation_score_lowered_rule() {
    let f = mutation_score_lowered("src/a.ts", 7, Some(90.0), 60.0).expect("a finding");
    assert_eq!(f.kind, MutationScoreLowered);
    assert_eq!((f.file.as_str(), f.line), ("src/a.ts", 7));
    assert!(
        f.message.contains("90") && f.message.contains("60"),
        "{}",
        f.message
    );
    assert!(mutation_score_lowered("src/a.ts", 7, Some(60.0), 60.0).is_none());
    assert!(mutation_score_lowered("src/a.ts", 7, Some(60.0), 80.0).is_none());
    assert!(mutation_score_lowered("src/a.ts", 7, None, 10.0).is_none());
}

// ---------- detect over git ----------

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=QED Test",
            "-c",
            "user.email=qed@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn detect_compares_two_commits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/discount.test.ts"), TEST_BASE).unwrap();
    std::fs::write(root.join("src/discount.qed.ts"), SPEC_BASE).unwrap();
    std::fs::write(root.join("src/util.ts"), "export const a = 1;\n").unwrap();
    std::fs::write(root.join("README.md"), "hi\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);

    std::fs::write(
        root.join("src/discount.test.ts"),
        TEST_BASE.replace("it(\"never negative\"", "it.skip(\"never negative\""),
    )
    .unwrap();
    std::fs::remove_file(root.join("src/discount.qed.ts")).unwrap();
    std::fs::write(root.join("src/util.ts"), "export const a = 1 as any;\n").unwrap();
    std::fs::write(root.join("src/new.ts"), "export const b = 2;\n").unwrap();
    std::fs::write(root.join("README.md"), "bye\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "head"]);
    let head = git(root, &["rev-parse", "HEAD"]);

    let changed: Vec<String> = [
        "src/util.ts",
        "README.md",
        "src/discount.test.ts",
        "src/discount.qed.ts",
        "src/new.ts",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let f = detect(root, &base, &head, &changed).unwrap();
    let got: Vec<(&str, WeakeningKind)> = f.iter().map(|f| (f.file.as_str(), f.kind)).collect();
    assert_eq!(
        got,
        vec![
            ("src/discount.qed.ts", SpecDeleted),
            ("src/discount.test.ts", TestSkipped),
            ("src/util.ts", TypeEscapeAdded),
        ],
        "{f:?}"
    );

    let err = detect(root, "nope-not-a-ref", &head, &changed).unwrap_err();
    assert_eq!(err.kind, qedseal::core::errors::ErrorKind::GitRefNotFound);
}

// ---------------------------------------------------------------------------
// T5: opt-ins and Dafny models.
// ---------------------------------------------------------------------------

const T5_SPEC: &str = r#"import fc from "fast-check";
import { defineSpec } from "@qedseal/typescript";
export default defineSpec(
  { clamp: { "in range": fc.property(fc.integer(), (x) => x === x) } },
  { numRuns: 200, t5: { clamp: fc.tuple(fc.integer(), fc.integer(), fc.integer()) } },
);
"#;

#[test]
fn dropping_or_changing_a_t5_opt_in_is_a_weakening() {
    let dropped = T5_SPEC.replace(
        ", t5: { clamp: fc.tuple(fc.integer(), fc.integer(), fc.integer()) }",
        "",
    );
    let f = cmp("src/m.qed.ts", Some(T5_SPEC), Some(&dropped));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, PropertyRemoved);
    assert!(f[0].message.contains("T5 opt-in for 'clamp'"), "{f:?}");
    let narrowed = T5_SPEC.replace(
        "fc.tuple(fc.integer(), fc.integer(), fc.integer())",
        "fc.tuple(fc.constant(0), fc.constant(0), fc.constant(0))",
    );
    assert_eq!(
        kinds("src/m.qed.ts", T5_SPEC, &narrowed),
        vec![PropertyChanged]
    );

    let py_base = "from qedseal_python import define_spec\nspec = define_spec(t5={\"clamp\": st.tuples(a, a, a)})\n";
    let py_head = "from qedseal_python import define_spec\nspec = define_spec()\n";
    let f = cmp("src/m.qed.py", Some(py_base), Some(py_head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].message.contains("T5 opt-in for 'clamp'"), "{f:?}");
}

const MODEL: &str = "function clamp(x: int, lo: int, hi: int): int\n  requires lo <= hi\n{\n  if x < lo then lo else if x > hi then hi else x\n}\n";

#[test]
fn proof_escapes_added_to_a_model_are_weakenings() {
    let head = MODEL.replace("{\n  if", "{\n  assume lo <= hi;\n  if");
    let f = cmp("src/m.qed.dfy", Some(MODEL), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, ProofEscapeAdded);
    assert_eq!(f[0].line, 4);
    let axiom = MODEL
        .replace("function clamp", "function {:axiom} clamp")
        .replace(
            "{\n  if x < lo then lo else if x > hi then hi else x\n}\n",
            "",
        );
    assert_eq!(
        kinds("src/m.qed.dfy", MODEL, &axiom),
        vec![ProofEscapeAdded]
    );
    let off = MODEL.replace("function clamp", "function {:verify false} clamp");
    assert_eq!(kinds("src/m.qed.dfy", MODEL, &off), vec![ProofEscapeAdded]);
    // One that was already there, or only in a comment, is not new.
    assert!(cmp("src/m.qed.dfy", Some(&head), Some(&head)).is_empty());
    let commented = MODEL.replace("{\n  if", "{\n  // assume lo <= hi;\n  if");
    assert!(cmp("src/m.qed.dfy", Some(MODEL), Some(&commented)).is_empty());
    let deleted = cmp("src/m.qed.dfy", Some(MODEL), None);
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].kind, SpecDeleted);
    // Other files with a .dfy extension are not models.
    assert!(cmp("src/other.dfy", Some(MODEL), Some(&head)).is_empty());
}

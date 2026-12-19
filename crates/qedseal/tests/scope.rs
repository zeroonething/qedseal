use qedseal::core::errors::ErrorKind;
use qedseal::scope::git::parse_hunk_ranges;
use qedseal::scope::{changed_scope, functions_in};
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

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

const BASE: &str = r#"export function add(a: number, b: number): number {
  return a + b;
}

export const sub = (a: number, b: number): number => {
  return a - b;
};

export class Cart {
  total(items: number[]): number {
    return items.reduce((s, x) => s + x, 0);
  }
}
"#;

#[test]
fn finds_functions_arrows_and_methods() {
    let fns = functions_in(BASE, "src/m.ts").unwrap();
    let names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["add", "sub", "Cart.total"]);
    assert_eq!((fns[0].start_line, fns[0].end_line), (1, 3));
    assert_eq!((fns[1].start_line, fns[1].end_line), (5, 7));
}

#[test]
fn parses_hunk_headers() {
    let d = "@@ -2 +2 @@\n-x\n+y\n@@ -10,0 +11,3 @@\n+a\n@@ -20,2 +22,0 @@\n";
    assert_eq!(parse_hunk_ranges(d), vec![(2, 2), (11, 13), (22, 22)]);
}

#[test]
fn scopes_changed_functions_only() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    write(d, "src/m.ts", BASE);
    write(
        d,
        "src/m.test.ts",
        "import { add } from './m';\nit('adds', () => { expect(add(1, 2)).toBe(3); });\n",
    );
    write(d, "README.md", "hi\n");
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);

    // Change only `sub`, add a new function, touch a test and a non-TS file.
    let head_src = BASE.replace("return a - b;", "return a - b - 0;")
        + "\nexport function mul(a: number, b: number): number {\n  return a * b;\n}\n";
    write(d, "src/m.ts", &head_src);
    write(
        d,
        "src/m.test.ts",
        "import { add } from './m';\nit('adds', () => { expect(add(2, 2)).toBe(4); });\n",
    );
    write(d, "README.md", "hello\n");
    git(d, &["commit", "-q", "-am", "head"]);

    let scope = changed_scope(d, &base, "HEAD").unwrap();
    let names: Vec<&str> = scope.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        ["sub", "mul"],
        "add and Cart.total did not change; tests are not functions in scope"
    );
    assert_eq!(
        scope.changed_files,
        ["README.md", "src/m.test.ts", "src/m.ts"]
    );
    assert_eq!(scope.base, base);
    assert_eq!(scope.functions[0].source_hash.len(), 64);
}

#[test]
fn whole_new_file_is_in_scope_and_deletions_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    write(d, "src/old.ts", "export function gone() { return 1; }\n");
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    std::fs::remove_file(d.join("src/old.ts")).unwrap();
    write(d, "src/new.ts", "export function fresh() { return 2; }\n");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "head"]);
    let scope = changed_scope(d, "HEAD~1", "HEAD").unwrap();
    assert_eq!(scope.functions.len(), 1);
    assert_eq!(scope.functions[0].name, "fresh");
    assert_eq!(scope.deleted_files, ["src/old.ts"]);
}

#[test]
fn unknown_ref_and_non_repo_have_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let err = changed_scope(dir.path(), "main", "HEAD").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotAGitRepo);
    git(dir.path(), &["init", "-q", "-b", "main"]);
    write(dir.path(), "a.ts", "export const a = 1;\n");
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "c"]);
    let err = changed_scope(dir.path(), "no-such-branch", "HEAD").unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitRefNotFound);
}

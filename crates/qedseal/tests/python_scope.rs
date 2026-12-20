use qedseal::scope::{changed_scope, functions_in, is_source_file};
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

const BASE: &str = r#"import functools


def add(a: int, b: int) -> int:
    return a + b


async def fetch(x: int) -> int:
    return x


@functools.lru_cache
def cached(n: int) -> int:
    def inner() -> int:
        return n
    return inner()


class Cart:
    def total(self, items: list[int]) -> int:
        return sum(items)

    @staticmethod
    def empty() -> list[int]:
        return []
"#;

#[test]
fn finds_python_functions_async_decorated_and_methods() {
    let fns = functions_in(BASE, "src/shop/m.py").unwrap();
    let names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        ["add", "fetch", "cached", "Cart.total", "Cart.empty"]
    );
    assert_eq!((fns[0].start_line, fns[0].end_line), (4, 5));
    assert_eq!((fns[1].start_line, fns[1].end_line), (8, 9));
    // A decorated function spans its decorators; nested functions belong to it.
    assert_eq!((fns[2].start_line, fns[2].end_line), (12, 16));
    assert_eq!((fns[4].start_line, fns[4].end_line), (23, 25));
}

#[test]
fn python_tests_specs_and_conftest_are_not_source() {
    assert!(is_source_file("src/shop/m.py"));
    assert!(!is_source_file("src/shop/m.qed.py"));
    assert!(!is_source_file("tests/test_m.py"));
    assert!(!is_source_file("src/shop/test_m.py"));
    assert!(!is_source_file("src/shop/m_test.py"));
    assert!(!is_source_file("conftest.py"));
    assert!(!is_source_file("src/shop/m.pyi"));
}

#[test]
fn changed_python_functions_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    write(root, "src/shop/m.py", BASE);
    write(
        root,
        "tests/test_m.py",
        "def test_add():\n    assert True\n",
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    let head = BASE
        .replace("return a + b", "return b + a")
        .replace("return sum(items)", "return sum(items, 0)");
    write(root, "src/shop/m.py", &head);
    write(root, "tests/test_m.py", "def test_add():\n    pass\n");
    git(root, &["commit", "-qam", "head"]);
    let scope = changed_scope(root, "HEAD~1", "HEAD").unwrap();
    let names: Vec<&str> = scope.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["add", "Cart.total"]);
    assert!(scope.changed_files.contains(&"tests/test_m.py".to_string()));
}

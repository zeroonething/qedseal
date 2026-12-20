use qedseal::core::errors::ErrorKind;
use qedseal::spec::draft::draft;
use qedseal::spec::{parse_spec, spec_for_source, spec_path_for};

const SPEC: &str = r#""""QEDseal spec for src/shop/pricing.py."""

from hypothesis import strategies as st

from qedseal_python import define_spec
from shop.pricing import Cart, clamp

spec = define_spec(num_runs=1_000, t4=["clamp"])

ints = st.integers(min_value=-1000, max_value=1000)


@spec.property("clamp", lo=ints, x=ints, hi=ints)
def values_inside_are_unchanged(lo: int, x: int, hi: int) -> None:
    lo, x, hi = sorted([lo, x, hi])
    assert clamp(x, lo, hi) == x


@spec.property('clamp')
def stays_in_range(x: int) -> None:
    assert 0 <= clamp(x, 0, 10) <= 10


@spec.property("total")
def total_is_sum(items: list[int]) -> None:
    assert Cart().total(items) == sum(items)


def helper() -> int:
    return 1
"#;

#[test]
fn parses_python_spec_shape() {
    let s = parse_spec("src/shop/pricing.qed.py", SPEC).unwrap();
    let keys: Vec<&str> = s.functions.keys().map(String::as_str).collect();
    assert_eq!(keys, ["clamp", "total"]);
    let clamp: Vec<&str> = s.functions["clamp"]
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(clamp, ["values_inside_are_unchanged", "stays_in_range"]);
    assert_eq!(s.functions["clamp"][0].line, 13);
    assert!(
        s.functions["clamp"][0]
            .text
            .contains("assert clamp(x, lo, hi) == x")
    );
    assert_eq!(s.num_runs, Some(1000));
    assert_eq!(s.t4, ["clamp"]);
    assert_eq!(s.hash.len(), 64);
}

#[test]
fn python_spec_without_define_spec_is_invalid() {
    let e = parse_spec("src/m.qed.py", "x = 1\n").unwrap_err();
    assert_eq!(e.kind, ErrorKind::SpecInvalid);
}

#[test]
fn python_spec_path_pairs() {
    assert_eq!(
        spec_path_for("src/shop/pricing.py"),
        "src/shop/pricing.qed.py"
    );
}

#[test]
fn drafts_python_spec_and_appends_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/shop")).unwrap();
    std::fs::write(
        root.join("src/shop/pricing.py"),
        "def clamp(x, lo, hi):\n    return x\n\nclass Cart:\n    def total(self, items):\n        return 0\n",
    )
    .unwrap();
    let d = draft(root, "src/shop/pricing.py", "clamp").unwrap();
    assert!(d.created_file);
    assert_eq!(d.spec_file, "src/shop/pricing.qed.py");
    let text = std::fs::read_to_string(root.join(&d.spec_file)).unwrap();
    assert!(text.contains("from shop.pricing import clamp"), "{text}");
    assert!(text.contains("from qedseal_python import define_spec"));

    let d2 = draft(root, "src/shop/pricing.py", "Cart.total").unwrap();
    assert!(!d2.created_file);
    let again = draft(root, "src/shop/pricing.py", "clamp").unwrap();
    assert!(again.next.contains("already has a spec entry"));

    let s = spec_for_source(root, "src/shop/pricing.py")
        .unwrap()
        .unwrap();
    let keys: Vec<&str> = s.functions.keys().map(String::as_str).collect();
    assert_eq!(keys, ["clamp", "total"]);
    assert!(s.t4.is_empty());
}

#[test]
fn typescript_specs_have_no_t4() {
    let s = parse_spec(
        "src/a.qed.ts",
        "import { defineSpec } from \"@qedseal/typescript\";\nexport default defineSpec({ f: { p: 1 } });\n",
    )
    .unwrap();
    assert!(s.t4.is_empty());
}

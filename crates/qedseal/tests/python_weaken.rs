//! Python evidence-weakening rules, positive and negative.

use qedseal::core::types::{WeakeningFinding, WeakeningKind};
use qedseal::weaken::compare_file;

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

const TEST_BASE: &str = r#"import pytest
import unittest

from shop.pricing import clamp


def test_clamp_inside():
    result = clamp(5, 0, 10)
    assert result == 5
    assert result >= 0


def test_clamp_raises():
    with pytest.raises(ValueError):
        clamp(1, 10, 0)


class TestCart:
    def test_total(self):
        assert sum([1, 2]) == 3


class CartCase(unittest.TestCase):
    def test_empty(self):
        self.assertEqual([], [])
"#;

const T: &str = "tests/test_pricing.py";

#[test]
fn unchanged_and_harmless_edits_are_clean() {
    assert!(kinds(T, TEST_BASE, TEST_BASE).is_empty());
    let more = TEST_BASE.replace(
        "    assert result >= 0\n",
        "    assert result >= 0\n    assert result <= 10\n",
    );
    assert!(kinds(T, TEST_BASE, &more).is_empty());
    let new_test = format!("{TEST_BASE}\n\ndef test_new():\n    assert clamp(0, 0, 0) == 0\n");
    assert!(kinds(T, TEST_BASE, &new_test).is_empty());
}

#[test]
fn deleted_assert_is_reported() {
    let head = TEST_BASE.replace("    assert result >= 0\n", "");
    assert_eq!(kinds(T, TEST_BASE, &head), [AssertionRemoved]);
}

#[test]
fn loosened_assert_is_reported() {
    let head = TEST_BASE.replace("assert result == 5", "assert result");
    assert_eq!(kinds(T, TEST_BASE, &head), [AssertionLoosened]);
    let head = TEST_BASE.replace(
        "self.assertEqual([], [])",
        "self.assertTrue([] == [] or True)",
    );
    assert_eq!(kinds(T, TEST_BASE, &head), [AssertionLoosened]);
    let head = TEST_BASE.replace("pytest.raises(ValueError)", "pytest.raises(Exception)");
    assert_eq!(kinds(T, TEST_BASE, &head), [AssertionLoosened]);
}

#[test]
fn removed_and_skipped_tests_are_reported() {
    let head = TEST_BASE.replace(
        "def test_clamp_raises():\n    with pytest.raises(ValueError):\n        clamp(1, 10, 0)\n",
        "",
    );
    assert_eq!(kinds(T, TEST_BASE, &head), [TestRemoved]);
    let head = TEST_BASE.replace(
        "def test_clamp_inside():",
        "@pytest.mark.skip(reason=\"flaky\")\ndef test_clamp_inside():",
    );
    let f = cmp(T, Some(TEST_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, TestSkipped);
    assert!(f[0].message.contains("TestCart") || f[0].message.contains("test_clamp_inside"));
    let head = TEST_BASE.replace("class TestCart:", "@pytest.mark.xfail\nclass TestCart:");
    assert_eq!(kinds(T, TEST_BASE, &head), [TestSkipped]);
    let head = TEST_BASE.replace(
        "        self.assertEqual([], [])",
        "        self.skipTest(\"later\")\n        self.assertEqual([], [])",
    );
    assert_eq!(kinds(T, TEST_BASE, &head), [TestSkipped]);
    let head = TEST_BASE.replace(
        "import unittest\n",
        "import unittest\n\npytestmark = pytest.mark.skip\n",
    );
    assert_eq!(kinds(T, TEST_BASE, &head), [TestSkipped; 4]);
}

#[test]
fn deleted_test_file_is_reported() {
    assert_eq!(
        cmp(T, Some(TEST_BASE), None)
            .into_iter()
            .map(|f| f.kind)
            .collect::<Vec<_>>(),
        [TestFileDeleted]
    );
}

const SRC: &str = "from typing import Any\n\n\ndef clamp(x: int, lo: int, hi: int) -> int:\n    return max(lo, min(x, hi))\n";

#[test]
fn type_escapes_and_lint_disables_in_source() {
    let p = "src/shop/pricing.py";
    let head = SRC.replace(
        "return max(lo, min(x, hi))",
        "return max(lo, min(x, hi))  # type: ignore",
    );
    assert_eq!(kinds(p, SRC, &head), [TypeEscapeAdded]);
    let head = SRC.replace("x: int, lo", "x: Any, lo");
    assert_eq!(kinds(p, SRC, &head), [TypeEscapeAdded]);
    let head = SRC.replace(
        "return max(lo, min(x, hi))",
        "return cast(Any, max(lo, min(x, hi)))",
    );
    assert_eq!(kinds(p, SRC, &head), [TypeEscapeAdded]);
    let head = SRC.replace(
        "from typing import Any\n",
        "from typing import Any  # noqa: F401\n",
    );
    assert_eq!(kinds(p, SRC, &head), [LintDisableAdded]);
    // The import of Any alone is not an escape.
    assert!(kinds(p, "def f():\n    pass\n", SRC).is_empty());
}

const SPEC_BASE: &str = r#"from hypothesis import settings, strategies as st

from qedseal_python import define_spec
from shop.pricing import clamp

spec = define_spec(num_runs=500, t4=["clamp"])


@spec.property("clamp", x=st.integers())
def stays_in_range(x: int) -> None:
    assert 0 <= clamp(x, 0, 10) <= 10


@spec.property("clamp")
@settings(max_examples=300)
def fixed_point(x: int) -> None:
    assert clamp(clamp(x, 0, 10), 0, 10) == clamp(x, 0, 10)
"#;

const S: &str = "src/shop/pricing.qed.py";

#[test]
fn spec_weakenings() {
    assert!(kinds(S, SPEC_BASE, SPEC_BASE).is_empty());
    let reformatted = SPEC_BASE.replace(
        "assert 0 <= clamp(x, 0, 10) <= 10",
        "assert 0 <= clamp(x,  0, 10) <= 10",
    );
    assert!(kinds(S, SPEC_BASE, &reformatted).is_empty());
    let head = SPEC_BASE.replace(
        "@spec.property(\"clamp\", x=st.integers())\ndef stays_in_range(x: int) -> None:\n    assert 0 <= clamp(x, 0, 10) <= 10\n",
        "",
    );
    assert_eq!(kinds(S, SPEC_BASE, &head), [PropertyRemoved]);
    let head = SPEC_BASE.replace("<= 10\n", "<= 100\n");
    assert_eq!(kinds(S, SPEC_BASE, &head), [PropertyChanged]);
    let head = SPEC_BASE.replace("num_runs=500", "num_runs=50");
    assert_eq!(kinds(S, SPEC_BASE, &head), [RunCountLowered]);
    let head = SPEC_BASE.replace("max_examples=300", "max_examples=10");
    assert_eq!(
        kinds(S, SPEC_BASE, &head),
        [PropertyChanged, RunCountLowered]
    );
    let head = SPEC_BASE.replace(", t4=[\"clamp\"]", "");
    let f = cmp(S, Some(SPEC_BASE), Some(&head));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].kind, PropertyRemoved);
    assert!(f[0].message.contains("T4"));
    assert_eq!(
        cmp(S, Some(SPEC_BASE), None)
            .into_iter()
            .map(|f| f.kind)
            .collect::<Vec<_>>(),
        [SpecDeleted]
    );
}

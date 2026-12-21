//! Python facts for the weakening rules: pytest and unittest tests, `assert`
//! statements, `*.qed.py` properties, `num_runs`/`max_examples`, type escapes
//! (`Any`, `# type: ignore`) and lint disables (`# noqa`).
//!
//! A child module of `detect`, so it fills the same [`Facts`] the TypeScript
//! extractor fills and every comparison rule applies unchanged.

use super::{
    Assertion, Facts, NumRuns, Occurrence, Property, TestCase, collapse, normalize, truncate,
};
use crate::core::syntax::{self, start_line, text, walk};
use std::collections::HashMap;
use tree_sitter::Node;

/// Decorator or `pytestmark` text that skips or expects failure.
fn skip_marker(t: &str) -> Option<&'static str> {
    [
        ("mark.skip", "pytest.mark.skip"),
        ("mark.xfail", "pytest.mark.xfail"),
        ("unittest.skip", "unittest.skip"),
        ("expectedFailure", "unittest.expectedFailure"),
    ]
    .into_iter()
    .find(|(needle, _)| t.contains(needle))
    .map(|(_, name)| name)
}

/// A call inside a test body that skips it at run time.
fn body_skip(body: Node<'_>, src: &str) -> Option<String> {
    let mut found = None;
    walk(body, |n| {
        if found.is_none()
            && n.kind() == "call"
            && let Some(f) = n.child_by_field_name("function")
        {
            let name = text(f, src);
            if matches!(name, "pytest.skip" | "pytest.xfail" | "self.skipTest") {
                found = Some(format!("{name}()"));
            }
        }
    });
    found
}

fn decorators<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    if node.kind() != "decorated_definition" {
        return Vec::new();
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() == "decorator")
        .collect()
}

fn definition(node: Node<'_>) -> Node<'_> {
    if node.kind() == "decorated_definition" {
        node.child_by_field_name("definition").unwrap_or(node)
    } else {
        node
    }
}

fn decorator_skip(node: Node<'_>, src: &str) -> Option<String> {
    decorators(node)
        .into_iter()
        .find_map(|d| skip_marker(text(d, src)).map(|m| format!("@{m}")))
}

fn args_text(call: Node<'_>, src: &str) -> Vec<String> {
    let Some(args) = call.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .map(|a| collapse(text(a, src)))
        .collect()
}

/// `assert` statements, `self.assert*(...)` and `pytest.raises/warns(...)` in a test body.
fn assertions(body: Node<'_>, src: &str) -> Vec<Assertion> {
    let mut out = Vec::new();
    walk(body, |n| match n.kind() {
        "assert_statement" => {
            let mut cursor = n.walk();
            let Some(expr) = n.named_children(&mut cursor).next() else {
                return;
            };
            out.push(Assertion {
                matcher: assert_matcher(expr, src),
                negated: false,
                args: Vec::new(),
                subject: truncate(&collapse(text(expr, src)), 80),
                line: start_line(n),
            });
        }
        "call" => {
            let Some(f) = n.child_by_field_name("function") else {
                return;
            };
            let name = text(f, src);
            if name.starts_with("self.assert")
                || name.starts_with("self.fail")
                || matches!(name, "pytest.raises" | "pytest.warns")
            {
                let args = args_text(n, src);
                out.push(Assertion {
                    matcher: name.to_string(),
                    negated: false,
                    subject: args.first().cloned().unwrap_or_default(),
                    args,
                    line: start_line(n),
                });
            }
        }
        _ => {}
    });
    out.sort_by_key(|a| a.line);
    out
}

/// `assert ==` and other comparisons are strong; `assert x is not None` and a
/// bare truthiness check are weak (see `detect::strength`).
fn assert_matcher(expr: Node<'_>, src: &str) -> String {
    if expr.kind() != "comparison_operator" {
        return "assert (truthy)".to_string();
    }
    let t = collapse(text(expr, src));
    if t.ends_with("is not None") {
        return "assert is not None".to_string();
    }
    let mut cursor = expr.walk();
    let op = expr
        .children(&mut cursor)
        .find(|c| !c.is_named())
        .map(|c| text(c, src).to_string())
        .unwrap_or_default();
    format!("assert {op}")
}

fn test_case(node: Node<'_>, key: String, inherited: Option<&str>, src: &str) -> Option<TestCase> {
    let def = definition(node);
    let body = def.child_by_field_name("body")?;
    let skip = inherited
        .map(str::to_string)
        .or_else(|| decorator_skip(node, src))
        .or_else(|| body_skip(body, src));
    Some(TestCase {
        key,
        line: start_line(def),
        skip,
        assertions: assertions(body, src),
    })
}

fn name_of(def: Node<'_>, src: &str) -> Option<String> {
    def.child_by_field_name("name")
        .map(|n| text(n, src).to_string())
}

fn extract_tests(root: Node<'_>, src: &str, facts: &mut Facts) {
    // `pytestmark = pytest.mark.skip` skips every test in the module.
    let mut module_skip = None;
    let mut cursor = root.walk();
    let top: Vec<Node<'_>> = root.named_children(&mut cursor).collect();
    for node in &top {
        if node.kind() == "expression_statement" {
            let t = text(*node, src);
            if t.trim_start().starts_with("pytestmark")
                && let Some(m) = skip_marker(t)
            {
                module_skip = Some(format!("pytestmark = {m}"));
            }
        }
    }
    for node in top {
        let def = definition(node);
        match def.kind() {
            "function_definition" => {
                if let Some(name) = name_of(def, src).filter(|n| n.starts_with("test"))
                    && let Some(t) = test_case(node, name, module_skip.as_deref(), src)
                {
                    facts.tests.push(t);
                }
            }
            "class_definition" => {
                let Some(cname) = name_of(def, src) else {
                    continue;
                };
                let class_skip = module_skip.clone().or_else(|| decorator_skip(node, src));
                let Some(body) = def.child_by_field_name("body") else {
                    continue;
                };
                let mut c = body.walk();
                for member in body.named_children(&mut c) {
                    let mdef = definition(member);
                    if mdef.kind() != "function_definition" {
                        continue;
                    }
                    if let Some(m) = name_of(mdef, src).filter(|n| n.starts_with("test"))
                        && let Some(t) =
                            test_case(member, format!("{cname}::{m}"), class_skip.as_deref(), src)
                    {
                        facts.tests.push(t);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Properties of a `*.qed.py` file, keyed `function/property`, plus one
/// `t4:<function>` entry per T4 opt-in so removing it is reported.
fn extract_properties(path: &str, src: &str) -> Vec<Property> {
    let Ok(spec) = crate::spec::parse_spec(path, src) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (function, props) in &spec.functions {
        for p in props {
            out.push(Property {
                key: format!("{function}/{}", p.name),
                value: normalize(&p.text),
                line: p.line,
            });
        }
    }
    for f in &spec.t4 {
        out.push(Property {
            key: format!("t4:{f}"),
            value: String::new(),
            line: 1,
        });
    }
    for f in &spec.t5 {
        out.push(Property {
            key: format!("t5:{f}"),
            value: String::new(),
            line: 1,
        });
    }
    out
}

/// Name of the innermost enclosing `def`; empty at module level.
fn enclosing_def(node: Node<'_>, src: &str) -> String {
    let mut cur = node.parent();
    while let Some(n) = cur {
        if n.kind() == "function_definition"
            && let Some(name) = name_of(n, src)
        {
            return name;
        }
        cur = n.parent();
    }
    String::new()
}

fn inside_import(node: Node<'_>) -> bool {
    let mut cur = node.parent();
    while let Some(n) = cur {
        if matches!(n.kind(), "import_statement" | "import_from_statement") {
            return true;
        }
        cur = n.parent();
    }
    false
}

pub(super) fn extract(
    source: &str,
    path: &str,
    occ: &dyn Fn(Node<'_>, String) -> Occurrence,
) -> crate::core::errors::QedResult<Facts> {
    let tree = syntax::parse(source, path)?;
    let root = tree.root_node();
    let mut facts = Facts::default();
    let spec = syntax::is_spec_file(path);
    if syntax::is_test_file(path) && !spec {
        extract_tests(root, source, &mut facts);
    }
    if spec {
        facts.properties = extract_properties(path, source);
    }
    let mut run_seen: HashMap<String, usize> = HashMap::new();
    walk(root, |node| match node.kind() {
        "identifier" => {
            // `Any` used anywhere but in an import: `x: Any`, `cast(Any, ...)`.
            if text(node, source) == "Any" && !inside_import(node) {
                facts.casts.push(occ(node, "Any".to_string()));
            }
        }
        "attribute" => {
            if text(node, source) == "typing.Any" {
                facts.casts.push(occ(node, "typing.Any".to_string()));
            }
        }
        "comment" => {
            let t = text(node, source);
            if let Some(d) = ["type: ignore", "pyright: ignore", "mypy: ignore-errors"]
                .iter()
                .find(|d| t.contains(*d))
            {
                facts.ts_directives.push(occ(node, format!("# {d}")));
            }
            if t.contains("noqa") || t.contains("pylint: disable") {
                facts
                    .lint_disables
                    .push(occ(node, truncate(&collapse(t), 60)));
            }
        }
        "keyword_argument" => {
            let (Some(name), Some(value)) = (
                node.child_by_field_name("name"),
                node.child_by_field_name("value"),
            ) else {
                return;
            };
            let label = text(name, source);
            if !matches!(label, "num_runs" | "max_examples") {
                return;
            }
            let value = (value.kind() == "integer")
                .then(|| text(value, source).replace('_', "").parse::<u64>().ok())
                .flatten();
            let context = enclosing_def(node, source);
            let n = run_seen.entry(format!("{label}:{context}")).or_insert(0);
            *n += 1;
            facts.num_runs.push(NumRuns {
                key: format!("{label}:{context}#{n}"),
                label: label.to_string(),
                context,
                value,
                line: start_line(node),
            });
        }
        _ => {}
    });
    Ok(facts)
}

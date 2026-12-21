//! Static discovery of Python `*.qed.py` spec files, read with tree-sitter and
//! never executed.
//!
//! Shape:
//!
//! ```python
//! from qedseal_python import define_spec
//! spec = define_spec(num_runs=200, t4=["clamp"], t5={"clamp": st.tuples(...)})  # all optional
//!
//! @spec.property("clamp", x=st.integers())
//! def stays_in_range(x: int) -> None:
//!     assert 0 <= clamp(x, 0, 10) <= 10
//! ```
//!
//! The decorator's first argument is the function the property covers (the
//! bare method name for a method), the property's name is its `def` name, and
//! `t4` lists the functions whose approved spec opts in to the T4 check, and
//! `t5` maps the functions that opt in to T5 to their arguments strategy.

use super::discover::{SpecFile, SpecProperty};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::syntax::{self, sha256_hex, start_line, text, walk};
use std::collections::BTreeMap;
use tree_sitter::Node;

/// The text of a Python string literal without its prefix and quotes.
fn string_value(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let t = text(node, source).trim_start_matches(|c: char| "rRbBuU".contains(c));
    let q = if t.starts_with("\"\"\"") || t.starts_with("'''") {
        3
    } else {
        1
    };
    (t.len() >= 2 * q).then(|| t[q..t.len() - q].to_string())
}

/// `name = define_spec(...)`: the variable name and the call's argument list.
fn find_define_spec<'t>(root: Node<'t>, source: &str) -> Option<(String, Node<'t>)> {
    let mut found = None;
    walk(root, |n| {
        if found.is_some() || n.kind() != "assignment" {
            return;
        }
        let (Some(left), Some(right)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) else {
            return;
        };
        if left.kind() != "identifier" || right.kind() != "call" {
            return;
        }
        let Some(f) = right.child_by_field_name("function") else {
            return;
        };
        let fname = text(f, source);
        if (fname == "define_spec" || fname.ends_with(".define_spec"))
            && let Some(args) = right.child_by_field_name("arguments")
        {
            found = Some((text(left, source).to_string(), args));
        }
    });
    found
}

fn keyword_args<'t>(args: Node<'t>, source: &str) -> BTreeMap<String, Node<'t>> {
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|a| a.kind() == "keyword_argument")
        .filter_map(|a| {
            let name = a.child_by_field_name("name")?;
            let value = a.child_by_field_name("value")?;
            Some((text(name, source).to_string(), value))
        })
        .collect()
}

/// The function name in `@<spec>.property("name", ...)`, if `decorator` is one.
fn property_target(decorator: Node<'_>, spec_var: &str, source: &str) -> Option<String> {
    let mut cursor = decorator.walk();
    let call = decorator
        .named_children(&mut cursor)
        .find(|c| c.kind() == "call")?;
    let f = call.child_by_field_name("function")?;
    if text(f, source) != format!("{spec_var}.property") {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let first = args.named_children(&mut cursor).next()?;
    string_value(first, source)
}

/// Parse a Python spec file's source text.
pub fn parse_python_spec(file: &str, source: &str) -> QedResult<SpecFile> {
    let tree = syntax::parse(source, file)?;
    let root = tree.root_node();
    let (spec_var, args) = find_define_spec(root, source).ok_or_else(|| {
        QedError::new(
            ErrorKind::SpecInvalid,
            "no `spec = define_spec(...)` assignment found",
        )
        .at(file, None)
        .next("start the file from `qedseal spec draft`")
    })?;
    let kwargs = keyword_args(args, source);
    let num_runs = kwargs
        .get("num_runs")
        .filter(|v| v.kind() == "integer")
        .and_then(|v| text(*v, source).replace('_', "").parse::<u32>().ok());
    let t4 = match kwargs.get("t4") {
        Some(v) if matches!(v.kind(), "list" | "tuple") => {
            let mut cursor = v.walk();
            v.named_children(&mut cursor)
                .map(|item| {
                    string_value(item, source).ok_or_else(|| {
                        QedError::new(
                            ErrorKind::SpecInvalid,
                            "define_spec(t4=...) must list function names as string literals",
                        )
                        .at(file, Some(start_line(item)))
                    })
                })
                .collect::<QedResult<Vec<String>>>()?
        }
        Some(v) => {
            return Err(QedError::new(
                ErrorKind::SpecInvalid,
                "define_spec(t4=...) must be a list of function names",
            )
            .at(file, Some(start_line(*v))));
        }
        None => Vec::new(),
    };
    let t5 = match kwargs.get("t5") {
        Some(v) if v.kind() == "dictionary" => {
            let mut cursor = v.walk();
            v.named_children(&mut cursor)
                .filter(|c| c.kind() == "pair")
                .map(|pair| {
                    pair.child_by_field_name("key")
                        .and_then(|k| string_value(k, source))
                        .ok_or_else(|| {
                            QedError::new(
                                ErrorKind::SpecInvalid,
                                "define_spec(t5=...) keys must be function names as string literals",
                            )
                            .at(file, Some(start_line(pair)))
                        })
                })
                .collect::<QedResult<Vec<String>>>()?
        }
        Some(v) => {
            return Err(QedError::new(
                ErrorKind::SpecInvalid,
                "define_spec(t5=...) must be a dict of function name to arguments strategy",
            )
            .at(file, Some(start_line(*v))));
        }
        None => Vec::new(),
    };
    let mut functions: BTreeMap<String, Vec<SpecProperty>> = BTreeMap::new();
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        if node.kind() != "decorated_definition" {
            continue;
        }
        let Some(def) = node.child_by_field_name("definition") else {
            continue;
        };
        let Some(name) = def.child_by_field_name("name") else {
            continue;
        };
        let mut dc = node.walk();
        for decorator in node
            .named_children(&mut dc)
            .filter(|c| c.kind() == "decorator")
        {
            if let Some(target) = property_target(decorator, &spec_var, source) {
                functions.entry(target).or_default().push(SpecProperty {
                    name: text(name, source).to_string(),
                    text: text(node, source).to_string(),
                    line: start_line(node),
                });
            }
        }
    }
    Ok(SpecFile {
        file: file.to_string(),
        hash: sha256_hex(source),
        functions,
        num_runs,
        t4,
        t5,
    })
}

/// Python module path of a source file: `src/shop/pricing.py` -> `shop.pricing`.
pub fn module_path(source_file: &str) -> String {
    let p = source_file.strip_prefix("src/").unwrap_or(source_file);
    let p = p.strip_suffix(".py").unwrap_or(p);
    let p = p.strip_suffix("/__init__").unwrap_or(p);
    p.replace('/', ".")
}

/// A placeholder property that fails on purpose until a real one is written.
pub fn placeholder(key: &str) -> String {
    format!(
        "\n\n@spec.property(\"{key}\")\ndef todo_describe_a_property_of_{key}() -> None:\n    # Describe what must always hold for {key}, then replace this property.\n    raise NotImplementedError(\"spec for {key} is not written yet\")\n"
    )
}

/// A new spec file for `source_file` holding a placeholder for `key`.
pub fn new_spec_file(source_file: &str, import_name: &str, key: &str) -> String {
    format!(
        "\"\"\"QEDseal spec for {source_file}: Hypothesis properties per function.\"\"\"\n\nfrom qedseal_python import define_spec\n\nfrom {} import {import_name}\n\nspec = define_spec()\n{}",
        module_path(source_file),
        placeholder(key)
    )
}

//! Static discovery of spec files (`*.qed.ts` here, `*.qed.py` in
//! [`super::pydiscover`]). Specs are never executed to be discovered: the core
//! reads their shape with tree-sitter.
//!
//! Shape: `export default defineSpec({ fnName: { "property name": <property>, ... }, ... }, { numRuns: 200 })`.
//! A spec `src/pricing.qed.ts` covers functions in `src/pricing.ts`.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::syntax::{self, sha256_hex};
use std::collections::BTreeMap;
use std::path::Path;
use tree_sitter::Node;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecProperty {
    pub name: String,
    /// Source text of the property expression.
    pub text: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecFile {
    /// Repo-relative path.
    pub file: String,
    /// sha256 of the file content.
    pub hash: String,
    /// Function name -> properties, in source order.
    pub functions: BTreeMap<String, Vec<SpecProperty>>,
    pub num_runs: Option<u32>,
    /// Functions whose spec opts in to the T4 check (Python, Rust and C/C++ specs).
    pub t4: Vec<String>,
    /// Functions whose spec opts in to T5 (`t5: { name: <arguments generator> }`).
    pub t5: Vec<String>,
}

/// `src/pricing.ts` -> `src/pricing.qed.ts`.
pub fn spec_path_for(source_file: &str) -> String {
    if let Some(lang) = syntax::Lang::of(source_file).filter(|l| l.is_native()) {
        return super::native::spec_path(lang, source_file);
    }
    match source_file.rfind('.') {
        Some(dot) if !source_file[dot..].contains('/') => {
            format!("{}.qed{}", &source_file[..dot], &source_file[dot..])
        }
        _ => format!("{source_file}.qed.ts"),
    }
}

/// `src/pricing.qed.ts` -> `src/pricing.ts`.
pub fn source_path_for(spec_file: &str) -> String {
    if let Some(lang) = syntax::Lang::of(spec_file).filter(|l| l.is_native())
        && let Some(source) = super::native::source_path(lang, spec_file)
    {
        return source;
    }
    spec_file.replacen(".qed.", ".", 1)
}

/// Strip quotes from a property key node.
fn key_name(node: Node<'_>, source: &str) -> String {
    let t = syntax::text(node, source);
    t.trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .to_string()
}

fn find_define_spec<'t>(root: Node<'t>, source: &str) -> Option<Node<'t>> {
    let mut found = None;
    syntax::walk(root, |n| {
        if found.is_none()
            && n.kind() == "call_expression"
            && let Some(f) = n.child_by_field_name("function")
        {
            let name = syntax::text(f, source);
            if name == "defineSpec" || name.ends_with(".defineSpec") {
                found = Some(n);
            }
        }
    });
    found
}

fn object_pairs<'t>(obj: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = obj.walk();
    obj.named_children(&mut cursor)
        .filter(|c| c.kind() == "pair")
        .collect()
}

/// Parse spec source text, in the language its file name says.
pub fn parse_spec(file: &str, source: &str) -> QedResult<SpecFile> {
    match syntax::Lang::of(file) {
        Some(syntax::Lang::Python) => return super::pydiscover::parse_python_spec(file, source),
        Some(lang) if lang.is_native() => {
            return super::native::parse_native_spec(lang, file, source);
        }
        _ => {}
    }
    let tree = syntax::parse(source, file)?;
    let call = find_define_spec(tree.root_node(), source).ok_or_else(|| {
        QedError::new(ErrorKind::SpecInvalid, "no defineSpec(...) call found").at(file, None)
    })?;
    let args = call.child_by_field_name("arguments").ok_or_else(|| {
        QedError::new(ErrorKind::SpecInvalid, "defineSpec has no arguments").at(file, None)
    })?;
    let mut cursor = args.walk();
    let arg_nodes: Vec<Node<'_>> = args.named_children(&mut cursor).collect();
    let first = arg_nodes
        .first()
        .filter(|n| n.kind() == "object")
        .ok_or_else(|| {
            QedError::new(
                ErrorKind::SpecInvalid,
                "defineSpec's first argument must be an object literal",
            )
            .at(file, Some(syntax::start_line(call)))
        })?;
    let mut functions = BTreeMap::new();
    for pair in object_pairs(*first) {
        let (Some(k), Some(v)) = (
            pair.child_by_field_name("key"),
            pair.child_by_field_name("value"),
        ) else {
            continue;
        };
        if v.kind() != "object" {
            return Err(QedError::new(
                ErrorKind::SpecInvalid,
                format!(
                    "properties of '{}' must be an object literal",
                    key_name(k, source)
                ),
            )
            .at(file, Some(syntax::start_line(v))));
        }
        let props = object_pairs(v)
            .into_iter()
            .filter_map(|p| {
                let (pk, pv) = (
                    p.child_by_field_name("key")?,
                    p.child_by_field_name("value")?,
                );
                Some(SpecProperty {
                    name: key_name(pk, source),
                    text: syntax::text(pv, source).to_string(),
                    line: syntax::start_line(p),
                })
            })
            .collect();
        functions.insert(key_name(k, source), props);
    }
    let opts = arg_nodes.get(1).filter(|n| n.kind() == "object");
    let option = |name: &str| {
        opts.and_then(|o| {
            object_pairs(*o).into_iter().find_map(|p| {
                let k = p.child_by_field_name("key")?;
                (key_name(k, source) == name).then(|| p.child_by_field_name("value"))?
            })
        })
    };
    let num_runs = option("numRuns")
        .and_then(|v| syntax::text(v, source).replace('_', "").parse::<u32>().ok());
    let t5 = match option("t5") {
        Some(v) if v.kind() == "object" => object_pairs(v)
            .into_iter()
            .filter_map(|p| p.child_by_field_name("key"))
            .map(|k| key_name(k, source))
            .collect(),
        Some(v) => {
            return Err(QedError::new(
                ErrorKind::SpecInvalid,
                "defineSpec's `t5` option must be an object literal: { functionName: argumentsArbitrary }",
            )
            .at(file, Some(syntax::start_line(v))));
        }
        None => Vec::new(),
    };
    Ok(SpecFile {
        file: file.to_string(),
        hash: sha256_hex(source),
        functions,
        num_runs,
        t4: Vec::new(),
        t5,
    })
}

/// Byte offset just after the `{` that opens defineSpec's first argument, so
/// a draft entry can be inserted whatever the formatting around it.
pub fn functions_object_open(file: &str, source: &str) -> QedResult<usize> {
    let tree = syntax::parse(source, file)?;
    let call = find_define_spec(tree.root_node(), source).ok_or_else(|| {
        QedError::new(ErrorKind::SpecInvalid, "no defineSpec(...) call found").at(file, None)
    })?;
    let args = call.child_by_field_name("arguments").ok_or_else(|| {
        QedError::new(ErrorKind::SpecInvalid, "defineSpec has no arguments").at(file, None)
    })?;
    let mut cursor = args.walk();
    let first = args
        .named_children(&mut cursor)
        .next()
        .filter(|n| n.kind() == "object")
        .ok_or_else(|| {
            QedError::new(
                ErrorKind::SpecInvalid,
                "defineSpec's first argument must be an object literal",
            )
            .at(file, Some(syntax::start_line(call)))
        })?;
    Ok(first.start_byte() + 1)
}

/// Read and parse the spec for a source file, if one exists in the working tree.
pub fn spec_for_source(root: &Path, source_file: &str) -> QedResult<Option<SpecFile>> {
    let rel = spec_path_for(source_file);
    let path = root.join(&rel);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)?;
    parse_spec(&rel, &text).map(Some)
}

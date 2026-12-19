//! Which functions changed between a base and a head commit.

use super::git::{self, ChangeStatus};
use crate::core::errors::QedResult;
use crate::core::tsparse::{
    self, end_line, is_spec_file, is_test_file, is_ts_like, sha256_hex, start_line,
};
use crate::core::types::FunctionRef;
use serde::Serialize;
use std::path::Path;
use tree_sitter::Node;

/// A function found in a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFunction {
    pub name: String,
    pub start_line: u32,
    pub end_line: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    /// Resolved base commit SHA.
    pub base: String,
    /// Resolved head commit SHA.
    pub head: String,
    /// Every changed path (tests, specs and deleted files included).
    pub changed_files: Vec<String>,
    /// Paths deleted at head.
    pub deleted_files: Vec<String>,
    /// Changed source functions (tests and specs excluded).
    pub functions: Vec<FunctionRef>,
}

fn name_of(node: Node<'_>, source: &str) -> Option<String> {
    node.child_by_field_name("name")
        .map(|n| tsparse::text(n, source).to_string())
}

fn is_function_value(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "function" | "generator_function"
    )
}

/// Functions declared in a TypeScript/JavaScript source: function declarations,
/// `const f = () => ...` / `const f = function ...`, and class methods
/// (named `Class.method`). Nested functions are reported under their outer
/// function, not separately.
pub fn functions_in(source: &str, path: &str) -> QedResult<Vec<FoundFunction>> {
    let tree = tsparse::parse(source, path)?;
    let mut found = Vec::new();
    collect(tree.root_node(), source, None, &mut found);
    found.sort_by_key(|f| f.start_line);
    Ok(found)
}

fn push(found: &mut Vec<FoundFunction>, name: String, node: Node<'_>, source: &str) {
    found.push(FoundFunction {
        name,
        start_line: start_line(node),
        end_line: end_line(node),
        text: tsparse::text(node, source).to_string(),
    });
}

fn collect(node: Node<'_>, source: &str, class: Option<&str>, found: &mut Vec<FoundFunction>) {
    match node.kind() {
        "function_declaration" | "generator_function_declaration" => {
            if let Some(name) = name_of(node, source) {
                push(found, name, node, source);
            }
            return;
        }
        "lexical_declaration" | "variable_declaration" => {
            let mut cursor = node.walk();
            let mut any = false;
            for decl in node.named_children(&mut cursor) {
                if decl.kind() != "variable_declarator" {
                    continue;
                }
                let value = decl.child_by_field_name("value");
                if let (Some(name), Some(value)) = (name_of(decl, source), value)
                    && is_function_value(value)
                {
                    // Span the whole declaration so `export const f = ...` lines count.
                    push(found, name, node, source);
                    any = true;
                }
            }
            if any {
                return;
            }
        }
        "class_declaration" | "abstract_class_declaration" | "class" => {
            let cname = name_of(node, source).unwrap_or_else(|| "<anonymous class>".into());
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for member in body.named_children(&mut cursor) {
                    collect(member, source, Some(&cname), found);
                }
            }
            return;
        }
        "method_definition" => {
            if let (Some(c), Some(name)) = (class, name_of(node, source)) {
                push(found, format!("{c}.{name}"), node, source);
            }
            return;
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect(child, source, class, found);
    }
}

fn overlaps(f: &FoundFunction, ranges: &[(u32, u32)]) -> bool {
    ranges
        .iter()
        .any(|&(a, b)| a <= f.end_line && b >= f.start_line)
}

/// Is this a source file whose functions are in scope?
pub fn is_source_file(path: &str) -> bool {
    is_ts_like(path) && !is_test_file(path) && !is_spec_file(path)
}

/// Changed files and changed functions between `base` and `head` (refs or SHAs).
pub fn changed_scope(root: &Path, base: &str, head: &str) -> QedResult<Scope> {
    git::require_repo(root)?;
    let base_sha = git::resolve_ref(root, base)?;
    let head_sha = git::resolve_ref(root, head)?;
    let files = git::changed_files(root, &base_sha, &head_sha)?;
    let mut functions = Vec::new();
    let mut deleted = Vec::new();
    for file in &files {
        if file.status == ChangeStatus::Deleted {
            deleted.push(file.path.clone());
            continue;
        }
        if !is_source_file(&file.path) {
            continue;
        }
        let Some(source) = git::show(root, &head_sha, &file.path)? else {
            continue;
        };
        let found = functions_in(&source, &file.path)?;
        let all_new = matches!(file.status, ChangeStatus::Added);
        let ranges = if all_new {
            Vec::new()
        } else {
            git::changed_head_ranges(root, &base_sha, &head_sha, &file.path)?
        };
        for f in found {
            if all_new || overlaps(&f, &ranges) {
                functions.push(FunctionRef {
                    file: file.path.clone(),
                    name: f.name,
                    start_line: f.start_line,
                    end_line: f.end_line,
                    source_hash: sha256_hex(&f.text),
                });
            }
        }
    }
    functions.sort_by(|a, b| (a.file.as_str(), a.start_line).cmp(&(b.file.as_str(), b.start_line)));
    Ok(Scope {
        base: base_sha,
        head: head_sha,
        changed_files: files.into_iter().map(|f| f.path).collect(),
        deleted_files: deleted,
        functions,
    })
}

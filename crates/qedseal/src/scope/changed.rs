//! Which functions changed between a base and a head commit.

use super::git::{self, ChangeStatus};
use crate::core::errors::QedResult;
use crate::core::syntax::{
    self, Lang, end_line, is_spec_file, is_test_file, sha256_hex, start_line,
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
        .map(|n| syntax::text(n, source).to_string())
}

fn is_function_value(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "function" | "generator_function"
    )
}

/// Functions declared in a source file. TypeScript/JavaScript: function
/// declarations, `const f = () => ...` / `const f = function ...`, and class
/// methods. Python: `def` and `async def`, decorated ones spanning their
/// decorators, and methods. Methods are named `Class.method`; nested functions
/// are reported under their outer function, not separately.
pub fn functions_in(source: &str, path: &str) -> QedResult<Vec<FoundFunction>> {
    let tree = syntax::parse(source, path)?;
    let mut found = Vec::new();
    match Lang::of(path) {
        Some(Lang::Python) => collect_python(tree.root_node(), source, None, &mut found),
        Some(lang) if lang.is_native() => {
            collect_native(lang, tree.root_node(), source, None, &mut found);
            if lang == Lang::Elixir {
                merge_clauses(&mut found, source);
            }
        }
        _ => collect(tree.root_node(), source, None, &mut found),
    }
    found.sort_by_key(|f| f.start_line);
    Ok(found)
}

fn push(found: &mut Vec<FoundFunction>, name: String, node: Node<'_>, source: &str) {
    found.push(FoundFunction {
        name,
        start_line: start_line(node),
        end_line: end_line(node),
        text: syntax::text(node, source).to_string(),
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

fn collect_python(
    node: Node<'_>,
    source: &str,
    class: Option<&str>,
    found: &mut Vec<FoundFunction>,
) {
    // A decorated definition spans its decorators; the name comes from the
    // definition inside it.
    let (outer, def) = if node.kind() == "decorated_definition" {
        match node.child_by_field_name("definition") {
            Some(d) => (node, d),
            None => return,
        }
    } else {
        (node, node)
    };
    match def.kind() {
        "function_definition" => {
            if let Some(name) = name_of(def, source) {
                let name = match class {
                    Some(c) => format!("{c}.{name}"),
                    None => name,
                };
                push(found, name, outer, source);
            }
        }
        "class_definition" => {
            let own = name_of(def, source).unwrap_or_else(|| "<anonymous class>".into());
            // Nested classes keep their full path: `Outer.Inner.method`.
            let cname = match class {
                Some(c) => format!("{c}.{own}"),
                None => own,
            };
            if let Some(body) = def.child_by_field_name("body") {
                let mut cursor = body.walk();
                for member in body.named_children(&mut cursor) {
                    collect_python(member, source, Some(&cname), found);
                }
            }
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_python(child, source, class, found);
            }
        }
    }
}

/// `Outer.name`, or `name` at the top level.
fn qualified(container: Option<&str>, name: &str) -> String {
    match container {
        Some(c) => format!("{c}.{name}"),
        None => name.to_string(),
    }
}

/// The name a C or C++ function definition declares, following its
/// declarator chain (`int *f(void)`, `int Cart::total() const`).
fn c_declarator_name(node: Node<'_>, source: &str) -> Option<String> {
    let mut d = node.child_by_field_name("declarator")?;
    loop {
        match d.kind() {
            "identifier"
            | "field_identifier"
            | "qualified_identifier"
            | "destructor_name"
            | "operator_name" => return Some(syntax::text(d, source).replace("::", ".")),
            _ => d = d.child_by_field_name("declarator")?,
        }
    }
}

/// The receiver type of a Go method: `func (c *Cart) Total()` -> `Cart`.
fn go_receiver(node: Node<'_>, source: &str) -> Option<String> {
    let recv = node.child_by_field_name("receiver")?;
    let mut ty = None;
    syntax::walk(recv, |n| {
        if ty.is_none() && n.kind() == "type_identifier" {
            ty = Some(syntax::text(n, source).to_string());
        }
    });
    ty
}

/// The name of a Dart function or method declaration, from its signature.
fn dart_name(node: Node<'_>, source: &str) -> Option<String> {
    let mut name = None;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let sig = if child.kind() == "method_signature" {
            let mut c2 = child.walk();
            child.named_children(&mut c2).next()
        } else {
            Some(child)
        };
        if let Some(sig) = sig
            && sig.kind().ends_with("signature")
            && let Some(n) = name_of(sig, source)
        {
            name = Some(n);
            break;
        }
    }
    name
}

/// For an Elixir call node: the called identifier (`def`, `defmodule`, ...).
fn elixir_target<'s>(node: Node<'_>, source: &'s str) -> Option<&'s str> {
    let t = node.child_by_field_name("target")?;
    (t.kind() == "identifier").then(|| syntax::text(t, source))
}

/// The first argument of an Elixir call.
fn elixir_first_arg(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let args = node
        .named_children(&mut cursor)
        .find(|c| c.kind() == "arguments")?;
    let mut c2 = args.walk();
    args.named_children(&mut c2).next()
}

/// The function name in an Elixir `def` head: `clamp(x)`, `clamp(x) when ...`, `clamp`.
fn elixir_def_name(head: Node<'_>, source: &str) -> Option<String> {
    match head.kind() {
        "call" => elixir_target(head, source).map(String::from),
        "identifier" => Some(syntax::text(head, source).to_string()),
        "binary_operator" => elixir_def_name(head.child_by_field_name("left")?, source),
        _ => None,
    }
}

/// The type name of a Rust `impl` block: `impl<T> Trait for Cart<T>` -> `Cart`.
fn rust_impl_type(node: Node<'_>, source: &str) -> Option<String> {
    let t = syntax::text(node.child_by_field_name("type")?, source);
    let t = t.split('<').next().unwrap_or(t);
    Some(t.rsplit("::").next().unwrap_or(t).trim().to_string())
}

/// Functions in the languages served by built-in adapters. Methods are
/// `Type.method` (nested types `Outer.Inner.method`); Go methods take their
/// receiver type, Rust methods their `impl` type, Elixir functions their
/// module. Nested functions are reported under their outer function.
fn collect_native(
    lang: Lang,
    node: Node<'_>,
    source: &str,
    container: Option<&str>,
    found: &mut Vec<FoundFunction>,
) {
    let kind = node.kind();
    let named = || name_of(node, source);
    // A function: record it and stop descending.
    let function = match (lang, kind) {
        (Lang::Go, "function_declaration") => named(),
        (Lang::Go, "method_declaration") => named().map(|n| match go_receiver(node, source) {
            Some(r) => format!("{r}.{n}"),
            None => n,
        }),
        (Lang::Rust, "function_item") => named(),
        (Lang::Java, "method_declaration" | "constructor_declaration") => named(),
        (Lang::Kotlin, "function_declaration") => named(),
        (
            Lang::CSharp,
            "method_declaration" | "constructor_declaration" | "local_function_statement",
        ) => named(),
        (Lang::Php, "function_definition" | "method_declaration") => named(),
        (Lang::Ruby, "method" | "singleton_method") => named(),
        (Lang::C | Lang::Cpp, "function_definition") => c_declarator_name(node, source),
        (Lang::Scala, "function_definition") => named(),
        (Lang::Swift, "function_declaration" | "init_declaration") => {
            named().or_else(|| (kind == "init_declaration").then(|| "init".to_string()))
        }
        (Lang::Dart, "function_declaration" | "method_declaration") => dart_name(node, source),
        (Lang::Elixir, "call")
            if matches!(
                elixir_target(node, source),
                Some("def" | "defp" | "defmacro" | "defmacrop")
            ) =>
        {
            elixir_first_arg(node).and_then(|h| elixir_def_name(h, source))
        }
        _ => None,
    };
    if let Some(name) = function {
        let name = if name.contains('.') && matches!(lang, Lang::C | Lang::Cpp) {
            name
        } else {
            qualified(container, &name)
        };
        push(found, name, node, source);
        return;
    }
    // A container: descend with its name.
    let own: Option<String> = match (lang, kind) {
        (Lang::Rust, "impl_item") => rust_impl_type(node, source),
        (Lang::Rust, "trait_item") => named(),
        (
            Lang::Java,
            "class_declaration"
            | "interface_declaration"
            | "enum_declaration"
            | "record_declaration",
        ) => named(),
        (Lang::Kotlin, "class_declaration" | "object_declaration") => named(),
        (
            Lang::CSharp,
            "class_declaration"
            | "struct_declaration"
            | "record_declaration"
            | "interface_declaration",
        ) => named(),
        (
            Lang::Php,
            "class_declaration"
            | "trait_declaration"
            | "interface_declaration"
            | "enum_declaration",
        ) => named(),
        (Lang::Ruby, "class" | "module") => named().map(|n| n.replace("::", ".")),
        (Lang::Cpp, "class_specifier" | "struct_specifier") => named(),
        (Lang::Scala, "class_definition" | "object_definition" | "trait_definition") => named(),
        (Lang::Swift, "class_declaration" | "protocol_declaration") => named(),
        (Lang::Dart, "class_declaration" | "mixin_declaration" | "extension_declaration") => {
            named()
        }
        (Lang::Elixir, "call") if elixir_target(node, source) == Some("defmodule") => {
            elixir_first_arg(node).map(|a| syntax::text(a, source).to_string())
        }
        _ => None,
    };
    let next: Option<String> = match &own {
        Some(o) => Some(qualified(container, o)),
        None => container.map(String::from),
    };
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_native(lang, child, source, next.as_deref(), found);
    }
}

/// Elixir functions are defined clause by clause; adjacent clauses of one
/// function count as one function spanning them all.
fn merge_clauses(found: &mut Vec<FoundFunction>, source: &str) {
    found.sort_by_key(|f| f.start_line);
    let lines: Vec<&str> = source.lines().collect();
    let mut merged: Vec<FoundFunction> = Vec::new();
    for f in found.drain(..) {
        if let Some(last) = merged.last_mut()
            && last.name == f.name
        {
            last.end_line = last.end_line.max(f.end_line);
            let (a, b) = (last.start_line as usize - 1, last.end_line as usize);
            last.text = lines[a..b.min(lines.len())].join("\n");
            continue;
        }
        merged.push(f);
    }
    *found = merged;
}

fn overlaps(f: &FoundFunction, ranges: &[(u32, u32)]) -> bool {
    ranges
        .iter()
        .any(|&(a, b)| a <= f.end_line && b >= f.start_line)
}

/// Is this a source file whose functions are in scope?
pub fn is_source_file(path: &str) -> bool {
    Lang::of(path).is_some() && !is_test_file(path) && !is_spec_file(path)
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

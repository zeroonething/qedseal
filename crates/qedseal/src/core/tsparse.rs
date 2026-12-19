//! Tree-sitter TypeScript parsing shared by scoping, spec discovery and
//! weakening detection.

use super::errors::{ErrorKind, QedError, QedResult};
use sha2::{Digest, Sha256};
use tree_sitter::{Node, Parser, Tree};

/// Parse TypeScript (or TSX when `path` ends in .tsx/.jsx). JavaScript parses
/// with the TypeScript grammar too.
pub fn parse(source: &str, path: &str) -> QedResult<Tree> {
    let mut parser = Parser::new();
    let lang = if path.ends_with(".tsx") || path.ends_with(".jsx") {
        tree_sitter_typescript::LANGUAGE_TSX
    } else {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    parser
        .set_language(&lang.into())
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("tree-sitter language: {e}")))?;
    parser
        .parse(source, None)
        .ok_or_else(|| QedError::new(ErrorKind::Internal, format!("could not parse {path}")))
}

pub fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

/// 1-based start line.
pub fn start_line(node: Node<'_>) -> u32 {
    node.start_position().row as u32 + 1
}

/// 1-based end line, inclusive.
pub fn end_line(node: Node<'_>) -> u32 {
    node.end_position().row as u32 + 1
}

/// Depth-first walk over every named node.
pub fn walk<'t>(root: Node<'t>, mut f: impl FnMut(Node<'t>)) {
    let mut cursor = root.walk();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        f(node);
        let children: Vec<Node<'t>> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    }
}

pub fn is_ts_like(path: &str) -> bool {
    [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"]
        .iter()
        .any(|ext| path.ends_with(ext))
        && !path.ends_with(".d.ts")
}

pub fn is_test_file(path: &str) -> bool {
    path.contains(".test.")
        || path.contains(".spec.")
        || path.contains("/__tests__/")
        || path.starts_with("__tests__/")
}

pub fn is_spec_file(path: &str) -> bool {
    path.contains(".qed.")
}

pub fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes.as_ref()))
}

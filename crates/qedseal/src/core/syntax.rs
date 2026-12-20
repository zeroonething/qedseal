//! Tree-sitter parsing shared by scoping, spec discovery and weakening
//! detection. The language is chosen per file by its extension: TypeScript and
//! JavaScript, or Python.

use super::errors::{ErrorKind, QedError, QedResult};
use sha2::{Digest, Sha256};
use tree_sitter::{Node, Parser, Tree};

/// The languages QEDseal reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    TypeScript,
    Python,
}

impl Lang {
    /// The language of a path, by extension; `None` for anything else.
    pub fn of(path: &str) -> Option<Lang> {
        if is_ts_like(path) {
            Some(Lang::TypeScript)
        } else if is_python(path) {
            Some(Lang::Python)
        } else {
            None
        }
    }
}

/// Parse a source file with the grammar its extension calls for: Python for
/// .py, TSX for .tsx/.jsx, TypeScript otherwise (JavaScript parses with the
/// TypeScript grammar too).
pub fn parse(source: &str, path: &str) -> QedResult<Tree> {
    let mut parser = Parser::new();
    let lang = if is_python(path) {
        tree_sitter_python::LANGUAGE
    } else if path.ends_with(".tsx") || path.ends_with(".jsx") {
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

/// Python source (`.py`); stub files (`.pyi`) hold no behaviour and are left out.
pub fn is_python(path: &str) -> bool {
    path.ends_with(".py")
}

/// Is this a test file? TypeScript: `*.test.*`, `*.spec.*`, `__tests__/`.
/// Python: pytest's defaults `test_*.py` and `*_test.py`, `conftest.py`, and
/// anything under a `tests/` directory.
pub fn is_test_file(path: &str) -> bool {
    if is_python(path) {
        let name = path.rsplit('/').next().unwrap_or(path);
        return name.starts_with("test_")
            || name.ends_with("_test.py")
            || name == "conftest.py"
            || path.starts_with("tests/")
            || path.contains("/tests/");
    }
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

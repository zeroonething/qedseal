//! Tree-sitter parsing shared by scoping, spec discovery and weakening
//! detection. The language is chosen per file by its extension: TypeScript and
//! JavaScript, Python, and the languages the built-in adapters cover (Go,
//! Rust, Java, Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart, Elixir).

use super::errors::{ErrorKind, QedError, QedResult};
use sha2::{Digest, Sha256};
use tree_sitter::{Language, Node, Parser, Tree};

/// The languages QEDseal reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    TypeScript,
    Python,
    Go,
    Rust,
    Java,
    Kotlin,
    CSharp,
    Php,
    Ruby,
    C,
    Cpp,
    Scala,
    Swift,
    Dart,
    Elixir,
}

impl Lang {
    /// The languages served by adapters built into the `qedseal` binary.
    pub const NATIVE: [Lang; 13] = [
        Lang::Go,
        Lang::Rust,
        Lang::Java,
        Lang::Kotlin,
        Lang::CSharp,
        Lang::Php,
        Lang::Ruby,
        Lang::C,
        Lang::Cpp,
        Lang::Scala,
        Lang::Swift,
        Lang::Dart,
        Lang::Elixir,
    ];

    /// The language of a path, by extension; `None` for anything else.
    pub fn of(path: &str) -> Option<Lang> {
        if is_ts_like(path) {
            return Some(Lang::TypeScript);
        }
        if is_python(path) {
            return Some(Lang::Python);
        }
        let ext = path.rsplit_once('.').map(|(_, e)| e)?;
        if path.rsplit('/').next().is_some_and(|n| !n.contains('.')) {
            return None;
        }
        Some(match ext {
            "go" => Lang::Go,
            "rs" => Lang::Rust,
            "java" => Lang::Java,
            "kt" => Lang::Kotlin,
            "cs" => Lang::CSharp,
            "php" => Lang::Php,
            "rb" => Lang::Ruby,
            "c" | "h" => Lang::C,
            "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Lang::Cpp,
            "scala" => Lang::Scala,
            "swift" => Lang::Swift,
            "dart" => Lang::Dart,
            "ex" | "exs" => Lang::Elixir,
            _ => return None,
        })
    }

    /// The adapter id for this language (`qedseal adapter <id>`), also the
    /// language name receipts and docs use.
    pub fn id(self) -> &'static str {
        match self {
            Lang::TypeScript => "typescript",
            Lang::Python => "python",
            Lang::Go => "go",
            Lang::Rust => "rust",
            Lang::Java => "java",
            Lang::Kotlin => "kotlin",
            Lang::CSharp => "csharp",
            Lang::Php => "php",
            Lang::Ruby => "ruby",
            Lang::C => "c",
            Lang::Cpp => "cpp",
            Lang::Scala => "scala",
            Lang::Swift => "swift",
            Lang::Dart => "dart",
            Lang::Elixir => "elixir",
        }
    }

    /// The language for an adapter id.
    pub fn from_id(id: &str) -> Option<Lang> {
        [Lang::TypeScript, Lang::Python]
            .into_iter()
            .chain(Lang::NATIVE)
            .find(|l| l.id() == id)
    }

    /// A human-readable name.
    pub fn name(self) -> &'static str {
        match self {
            Lang::TypeScript => "TypeScript",
            Lang::Python => "Python",
            Lang::Go => "Go",
            Lang::Rust => "Rust",
            Lang::Java => "Java",
            Lang::Kotlin => "Kotlin",
            Lang::CSharp => "C#",
            Lang::Php => "PHP",
            Lang::Ruby => "Ruby",
            Lang::C => "C",
            Lang::Cpp => "C++",
            Lang::Scala => "Scala",
            Lang::Swift => "Swift",
            Lang::Dart => "Dart",
            Lang::Elixir => "Elixir",
        }
    }

    /// Served by an adapter built into the `qedseal` binary.
    pub fn is_native(self) -> bool {
        !matches!(self, Lang::TypeScript | Lang::Python)
    }

    /// The line-comment prefix.
    pub fn comment(self) -> &'static str {
        match self {
            Lang::Python | Lang::Ruby | Lang::Elixir => "#",
            _ => "//",
        }
    }

    fn grammar(self, path: &str) -> Language {
        match self {
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::TypeScript if path.ends_with(".tsx") || path.ends_with(".jsx") => {
                tree_sitter_typescript::LANGUAGE_TSX.into()
            }
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Java => tree_sitter_java::LANGUAGE.into(),
            Lang::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
            Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Lang::Ruby => tree_sitter_ruby::LANGUAGE.into(),
            Lang::C => tree_sitter_c::LANGUAGE.into(),
            Lang::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Lang::Scala => tree_sitter_scala::LANGUAGE.into(),
            Lang::Swift => tree_sitter_swift::LANGUAGE.into(),
            Lang::Dart => tree_sitter_dart::LANGUAGE.into(),
            Lang::Elixir => tree_sitter_elixir::LANGUAGE.into(),
        }
    }
}

/// Parse a source file with the grammar its extension calls for (TypeScript
/// for anything QEDseal does not otherwise know, as JavaScript parses with the
/// TypeScript grammar too).
pub fn parse(source: &str, path: &str) -> QedResult<Tree> {
    let mut parser = Parser::new();
    let lang = Lang::of(path).unwrap_or(Lang::TypeScript).grammar(path);
    parser
        .set_language(&lang)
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

/// Depth-first walk over every node, anonymous tokens included.
pub fn walk_all<'t>(root: Node<'t>, mut f: impl FnMut(Node<'t>)) {
    let mut cursor = root.walk();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        f(node);
        let children: Vec<Node<'t>> = node.children(&mut cursor).collect();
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
/// anything under a `tests/` directory. Other languages: their ecosystem's
/// test locations (see [`crate::spec::native::is_test_path`]).
pub fn is_test_file(path: &str) -> bool {
    if is_python(path) {
        let name = path.rsplit('/').next().unwrap_or(path);
        return name.starts_with("test_")
            || name.ends_with("_test.py")
            || name == "conftest.py"
            || path.starts_with("tests/")
            || path.contains("/tests/");
    }
    if let Some(lang) = Lang::of(path).filter(|l| l.is_native()) {
        return crate::spec::native::is_test_path(lang, path);
    }
    path.contains(".test.")
        || path.contains(".spec.")
        || path.contains("/__tests__/")
        || path.starts_with("__tests__/")
}

/// Is this a QEDseal spec file (`*.qed.ts`, `*.qed.py`, or a native
/// language's spec location such as `x_qed_test.go` or `XQedTest.java`)?
pub fn is_spec_file(path: &str) -> bool {
    match Lang::of(path).filter(|l| l.is_native()) {
        Some(lang) => crate::spec::native::is_spec_path(lang, path),
        None => path.contains(".qed."),
    }
}

pub fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes.as_ref()))
}

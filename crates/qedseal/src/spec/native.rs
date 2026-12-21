//! Specs for the languages the built-in adapters serve (Go, Rust, Java,
//! Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart, Elixir).
//!
//! A spec is an ordinary test file in the language's own test framework and
//! property library, placed where that ecosystem looks for tests. The core
//! never runs it to read it: marker comments say what it holds.
//!
//! ```text
//! // qedseal: runs=200 t4=clamp
//! // qedseal: property clamp "result is within the range"
//! <the property test, up to the next marker>
//! // qedseal: proof clamp
//! <a T4 proof harness (Kani for Rust, CBMC for C/C++)>
//! // qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000)
//! ```
//!
//! Ruby and Elixir use `#` instead of `//`.

use super::discover::{SpecFile, SpecProperty};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::syntax::{Lang, sha256_hex};
use std::collections::BTreeMap;

/// One argument of a T5 differential test: the Dafny types QEDseal compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgType {
    /// An integer in `lo..=hi`.
    Int(i64, i64),
    Bool,
    /// A sequence of integers in `lo..=hi`, of length `0..=max_len`.
    SeqInt {
        lo: i64,
        hi: i64,
        max_len: u32,
    },
}

impl ArgType {
    /// Parse `int(-10..10)`, `nat(0..100)`, `bool` or `seq(int(0..9), 8)`.
    pub fn parse(text: &str) -> Option<ArgType> {
        let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if t == "bool" {
            return Some(ArgType::Bool);
        }
        let range = |inner: &str| -> Option<(i64, i64)> {
            let (a, b) = inner.split_once("..")?;
            let (lo, hi) = (a.parse().ok()?, b.parse().ok()?);
            (lo <= hi).then_some((lo, hi))
        };
        if let Some(inner) = t.strip_prefix("int(").and_then(|r| r.strip_suffix(')')) {
            let (lo, hi) = range(inner)?;
            return Some(ArgType::Int(lo, hi));
        }
        if let Some(inner) = t.strip_prefix("nat(").and_then(|r| r.strip_suffix(')')) {
            let (lo, hi) = range(inner)?;
            return (lo >= 0).then_some(ArgType::Int(lo, hi));
        }
        if let Some(inner) = t.strip_prefix("seq(int(").and_then(|r| r.strip_suffix(')')) {
            let (elems, len) = inner.split_once("),")?;
            let (lo, hi) = range(elems)?;
            return Some(ArgType::SeqInt {
                lo,
                hi,
                max_len: len.parse().ok()?,
            });
        }
        None
    }
}

/// A marked block of a native spec: a property, a proof harness, or a T5
/// declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub function: String,
    /// The property name (empty for proofs and T5 declarations).
    pub name: String,
    /// The marker's line (1-based).
    pub line: u32,
    /// The last line of the block's text (1-based, inclusive).
    pub end_line: u32,
    /// The block's code, between this marker and the next.
    pub text: String,
    /// For a property run by QEDseal's own runner (`args=<types>` on the
    /// marker): the types of the inputs QEDseal generates for it.
    pub args: Option<Vec<ArgType>>,
    /// The marker's `args=` text as written, for weakening checks.
    pub args_text: Option<String>,
}

/// A parsed native spec.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeSpec {
    pub runs: Option<u32>,
    pub t4: Vec<String>,
    pub properties: Vec<Block>,
    pub proofs: Vec<Block>,
    /// T5 opt-ins with their argument types.
    pub t5: Vec<T5>,
}

/// A T5 opt-in: `qedseal: t5 clamp args=<types> requires=<expression>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct T5 {
    pub function: String,
    pub args: Vec<ArgType>,
    /// A precondition in the spec's language over `a0`, `a1`, ...: inputs
    /// outside it are not compared (the Dafny model's `requires`).
    pub requires: Option<String>,
    pub line: u32,
}

impl NativeSpec {
    pub fn properties_of<'a>(&'a self, function: &'a str) -> impl Iterator<Item = &'a Block> {
        self.properties
            .iter()
            .filter(move |b| b.function == function)
    }

    pub fn proofs_of<'a>(&'a self, function: &'a str) -> impl Iterator<Item = &'a Block> {
        self.proofs.iter().filter(move |b| b.function == function)
    }

    pub fn t5_of(&self, function: &str) -> Option<&T5> {
        self.t5.iter().find(|t| t.function == function)
    }
}

/// The marker on a line, if any: the text after `<comment> qedseal:`.
fn marker(line: &str, comment: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix(comment)?;
    let rest = rest.trim_start().strip_prefix("qedseal:")?;
    Some(rest.trim().to_string())
}

fn spec_error(file: &str, line: u32, msg: impl Into<String>) -> QedError {
    QedError::new(ErrorKind::SpecInvalid, msg).at(file, Some(line))
}

/// `clamp "result is within the range" args=...` ->
/// ("clamp", "result is within the range", Some("...")).
fn function_and_name(rest: &str) -> Option<(String, String, Option<String>)> {
    let (function, name) = rest.split_once(char::is_whitespace)?;
    let name = name.trim().strip_prefix('"')?;
    let (name, after) = name.split_once('"')?;
    let after = after.trim();
    let args = match after {
        "" => None,
        a => Some(a.strip_prefix("args=")?.trim().to_string()),
    };
    (!function.is_empty() && !name.is_empty())
        .then(|| (function.to_string(), name.to_string(), args))
}

fn parse_types(file: &str, lineno: u32, args: &str) -> QedResult<Vec<ArgType>> {
    let mut types = Vec::new();
    for a in split_args(args) {
        types.push(ArgType::parse(&a).ok_or_else(|| {
            spec_error(
                file,
                lineno,
                format!("unknown argument type `{a}`: use int(lo..hi), nat(lo..hi), bool or seq(int(lo..hi), maxLen)"),
            )
        })?);
    }
    Ok(types)
}

/// Split `a, int(0..9), seq(int(0..9), 4)` at top-level commas.
fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out.into_iter().map(|a| a.trim().to_string()).collect()
}

/// Parse a native spec's markers.
pub fn parse_native(lang: Lang, file: &str, source: &str) -> QedResult<NativeSpec> {
    let comment = lang.comment();
    let lines: Vec<&str> = source.lines().collect();
    let mut spec = NativeSpec::default();
    // (kind, function, name, marker line index)
    type Open = (
        &'static str,
        String,
        String,
        usize,
        Option<(Vec<ArgType>, String)>,
    );
    let mut open: Option<Open> = None;
    let close = |open: &mut Option<Open>, end: usize, spec: &mut NativeSpec| {
        if let Some((kind, function, name, at, args)) = open.take() {
            let body: Vec<&str> = lines[at + 1..end].to_vec();
            let last = body
                .iter()
                .rposition(|l| !l.trim().is_empty())
                .map(|i| at + 1 + i)
                .unwrap_or(at);
            let block = Block {
                function,
                name,
                line: at as u32 + 1,
                end_line: last as u32 + 1,
                text: body.join("\n").trim().to_string(),
                args_text: args.as_ref().map(|(_, t)| t.clone()),
                args: args.map(|(a, _)| a),
            };
            match kind {
                "property" => spec.properties.push(block),
                _ => spec.proofs.push(block),
            }
        }
    };
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = marker(line, comment) else {
            continue;
        };
        let lineno = i as u32 + 1;
        close(&mut open, i, &mut spec);
        let (word, rest) = m
            .split_once(char::is_whitespace)
            .unwrap_or((m.as_str(), ""));
        let rest = rest.trim();
        match word {
            "property" => {
                let (function, name, args) = function_and_name(rest).ok_or_else(|| {
                    spec_error(
                        file,
                        lineno,
                        "a property marker reads `qedseal: property <function> \"<name>\"` (optionally followed by `args=<types>`)",
                    )
                })?;
                let args = match args {
                    Some(a) => Some((parse_types(file, lineno, &a)?, a)),
                    None => None,
                };
                open = Some(("property", function, name, i, args));
            }
            "proof" => {
                if rest.is_empty() || rest.contains(char::is_whitespace) {
                    return Err(spec_error(
                        file,
                        lineno,
                        "a proof marker reads `qedseal: proof <function>`",
                    ));
                }
                open = Some(("proof", rest.to_string(), String::new(), i, None));
            }
            "t5" => {
                let (function, args) = rest
                    .split_once(char::is_whitespace)
                    .map(|(f, a)| (f.to_string(), a.trim()))
                    .ok_or_else(|| {
                        spec_error(
                            file,
                            lineno,
                            "a T5 marker reads `qedseal: t5 <function> args=<type>, ...`",
                        )
                    })?;
                let args = args.strip_prefix("args=").ok_or_else(|| {
                    spec_error(file, lineno, "a T5 marker needs `args=<type>, ...`")
                })?;
                let (args, requires) = match args.split_once(" requires=") {
                    Some((a, r)) => (a, Some(r.trim().to_string()).filter(|r| !r.is_empty())),
                    None => (args, None),
                };
                let types = parse_types(file, lineno, args)?;
                spec.t5.push(T5 {
                    function,
                    args: types,
                    requires,
                    line: lineno,
                });
            }
            _ => {
                // An options line: runs=N t4=a,b
                for opt in m.split_whitespace() {
                    match opt.split_once('=') {
                        Some(("runs", v)) => {
                            spec.runs = Some(v.replace('_', "").parse().map_err(|_| {
                                spec_error(
                                    file,
                                    lineno,
                                    format!("runs must be a number, got `{v}`"),
                                )
                            })?);
                        }
                        Some(("t4", v)) => spec
                            .t4
                            .extend(v.split(',').filter(|f| !f.is_empty()).map(String::from)),
                        _ => {
                            return Err(spec_error(
                                file,
                                lineno,
                                format!(
                                    "unknown qedseal marker `{m}`: use `runs=N t4=f`, `property f \"name\"`, `proof f` or `t5 f args=...`"
                                ),
                            ));
                        }
                    }
                }
            }
        }
    }
    close(&mut open, lines.len(), &mut spec);
    Ok(spec)
}

/// The core's view of a native spec: functions, properties and opt-ins.
pub fn parse_native_spec(lang: Lang, file: &str, source: &str) -> QedResult<SpecFile> {
    let native = parse_native(lang, file, source)?;
    let mut functions: BTreeMap<String, Vec<SpecProperty>> = BTreeMap::new();
    for p in &native.properties {
        functions
            .entry(p.function.clone())
            .or_default()
            .push(SpecProperty {
                name: p.name.clone(),
                text: p.text.clone(),
                line: p.line,
            });
    }
    Ok(SpecFile {
        file: file.to_string(),
        hash: sha256_hex(source),
        functions,
        num_runs: native.runs,
        t4: native.t4.clone(),
        t5: native.t5.iter().map(|t| t.function.clone()).collect(),
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn join(dir: &str, name: &str) -> String {
    if name.is_empty() {
        dir.to_string()
    } else if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

/// The JVM layout: `src/main/<l>/p/X.<ext>` -> `src/test/<l>/p/X<suffix>.<ext>`.
fn jvm_spec(path: &str, suffix: &str) -> String {
    let name = file_name(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let dir = dir_of(path).replacen("src/main/", "src/test/", 1);
    join(&dir, &format!("{}{suffix}.{ext}", stem(name)))
}

/// A tree mirrored under a test directory: `<path>/x.ext` -> `<root>/<path>/x<suffix>`.
fn mirrored(root: &str, path: &str, suffix: &str) -> String {
    join(
        &join(root, dir_of(path)),
        &format!("{}{suffix}", stem(file_name(path))),
    )
}

/// The spec file for a source file in a native language.
pub fn spec_path(lang: Lang, source: &str) -> String {
    match lang {
        Lang::Go => join(
            dir_of(source),
            &format!("{}_qed_test.go", stem(file_name(source))),
        ),
        Lang::Java | Lang::Kotlin => jvm_spec(source, "QedTest"),
        Lang::Scala => jvm_spec(source, "QedSpec"),
        Lang::Php => mirrored("tests/qed", source, ".qed.php"),
        Lang::Ruby => mirrored("test/qed", source, ".qed.rb"),
        Lang::Elixir => mirrored("test/qed", source, "_qed_test.exs"),
        Lang::Dart => mirrored("test/qed", source, ".qed.dart"),
        Lang::Swift => {
            // Sources/<Target>/rest/X.swift -> Tests/<Target>Tests/Qed/rest/XQedTests.swift
            let mut parts = source.splitn(3, '/');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("Sources"), Some(target), Some(rest)) => {
                    mirrored(&format!("Tests/{target}Tests/Qed"), rest, "QedTests.swift")
                }
                _ => mirrored("Tests/QedTests", source, "QedTests.swift"),
            }
        }
        // Rust, C#, C and C++ keep the spec beside the source: `x.qed.<ext>`.
        _ => {
            let name = file_name(source);
            let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            join(dir_of(source), &format!("{}.qed.{ext}", stem(name)))
        }
    }
}

/// The source file a native spec covers (the inverse of [`spec_path`]).
pub fn source_path(lang: Lang, spec: &str) -> Option<String> {
    let name = file_name(spec);
    let dir = dir_of(spec);
    let strip_root = |root: &str| -> Option<&str> {
        if dir == root {
            Some("")
        } else {
            dir.strip_prefix(root).and_then(|d| d.strip_prefix('/'))
        }
    };
    Some(match lang {
        Lang::Go => join(dir, &format!("{}.go", name.strip_suffix("_qed_test.go")?)),
        Lang::Java | Lang::Kotlin | Lang::Scala => {
            let (base, ext) = name.rsplit_once('.')?;
            let base = base
                .strip_suffix("QedTest")
                .or_else(|| base.strip_suffix("QedSpec"))?;
            join(
                &dir.replacen("src/test/", "src/main/", 1),
                &format!("{base}.{ext}"),
            )
        }
        Lang::Php => join(
            strip_root("tests/qed")?,
            &format!("{}.php", name.strip_suffix(".qed.php")?),
        ),
        Lang::Ruby => join(
            strip_root("test/qed")?,
            &format!("{}.rb", name.strip_suffix(".qed.rb")?),
        ),
        Lang::Elixir => join(
            strip_root("test/qed")?,
            &format!("{}.ex", name.strip_suffix("_qed_test.exs")?),
        ),
        Lang::Dart => join(
            strip_root("test/qed")?,
            &format!("{}.dart", name.strip_suffix(".qed.dart")?),
        ),
        Lang::Swift => {
            let base = name.strip_suffix("QedTests.swift")?;
            let mut parts = dir.splitn(4, '/');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("Tests"), Some("QedTests"), rest) => {
                    let rest = rest.map(|r| match parts.next() {
                        Some(more) => format!("{r}/{more}"),
                        None => r.to_string(),
                    });
                    join(&rest.unwrap_or_default(), &format!("{base}.swift"))
                }
                (Some("Tests"), Some(tt), Some("Qed")) => {
                    let target = tt.strip_suffix("Tests")?;
                    let rest = parts.next().unwrap_or("");
                    join(
                        &join(&format!("Sources/{target}"), rest),
                        &format!("{base}.swift"),
                    )
                }
                _ => return None,
            }
        }
        _ => {
            let (base, ext) = name.rsplit_once(".qed.")?;
            join(dir, &format!("{base}.{ext}"))
        }
    })
}

/// Is `path` a native spec file?
pub fn is_spec_path(lang: Lang, path: &str) -> bool {
    let name = file_name(path);
    match lang {
        Lang::Go => name.ends_with("_qed_test.go"),
        Lang::Java => name.ends_with("QedTest.java"),
        Lang::Kotlin => name.ends_with("QedTest.kt"),
        Lang::Scala => name.ends_with("QedSpec.scala"),
        Lang::Php => name.ends_with(".qed.php"),
        Lang::Ruby => name.ends_with(".qed.rb"),
        Lang::Elixir => name.ends_with("_qed_test.exs"),
        Lang::Dart => name.ends_with(".qed.dart"),
        Lang::Swift => name.ends_with("QedTests.swift"),
        _ => name.contains(".qed."),
    }
}

/// Is `path` a test file in its ecosystem's conventions?
pub fn is_test_path(lang: Lang, path: &str) -> bool {
    let name = file_name(path);
    let under = |d: &str| path.starts_with(&format!("{d}/")) || path.contains(&format!("/{d}/"));
    match lang {
        Lang::Go => name.ends_with("_test.go"),
        Lang::Rust => under("tests") || under("benches"),
        Lang::Java | Lang::Kotlin | Lang::Scala => {
            path.starts_with("src/test/")
                || path.contains("/src/test/")
                || ["Test.", "Tests.", "Spec.", "Suite."]
                    .iter()
                    .any(|s| name.contains(s))
        }
        Lang::CSharp => {
            path.split('/')
                .rev()
                .skip(1)
                .any(|d| d.ends_with("Tests") || d.ends_with("Test") || d.ends_with(".Tests"))
                || name.ends_with("Tests.cs")
                || name.ends_with("Test.cs")
        }
        Lang::Php => under("tests") || name.ends_with("Test.php"),
        Lang::Ruby => {
            under("spec")
                || under("test")
                || name.ends_with("_spec.rb")
                || name.ends_with("_test.rb")
        }
        Lang::C | Lang::Cpp => {
            under("test") || under("tests") || name.contains("_test.") || name.starts_with("test_")
        }
        Lang::Swift => under("Tests"),
        Lang::Dart => under("test") || under("integration_test") || name.ends_with("_test.dart"),
        Lang::Elixir => under("test") || name.ends_with("_test.exs"),
        Lang::TypeScript | Lang::Python => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_paths_round_trip() {
        let cases = [
            (
                Lang::Go,
                "pkg/pricing/clamp.go",
                "pkg/pricing/clamp_qed_test.go",
            ),
            (Lang::Rust, "src/pricing.rs", "src/pricing.qed.rs"),
            (
                Lang::Java,
                "src/main/java/shop/Pricing.java",
                "src/test/java/shop/PricingQedTest.java",
            ),
            (
                Lang::Kotlin,
                "app/src/main/kotlin/shop/Pricing.kt",
                "app/src/test/kotlin/shop/PricingQedTest.kt",
            ),
            (
                Lang::Scala,
                "src/main/scala/shop/Pricing.scala",
                "src/test/scala/shop/PricingQedSpec.scala",
            ),
            (
                Lang::CSharp,
                "src/Shop/Pricing.cs",
                "src/Shop/Pricing.qed.cs",
            ),
            (
                Lang::Php,
                "src/Pricing.php",
                "tests/qed/src/Pricing.qed.php",
            ),
            (
                Lang::Ruby,
                "lib/shop/pricing.rb",
                "test/qed/lib/shop/pricing.qed.rb",
            ),
            (
                Lang::Elixir,
                "lib/shop/pricing.ex",
                "test/qed/lib/shop/pricing_qed_test.exs",
            ),
            (
                Lang::Dart,
                "lib/pricing.dart",
                "test/qed/lib/pricing.qed.dart",
            ),
            (
                Lang::Swift,
                "Sources/Shop/Pricing.swift",
                "Tests/ShopTests/Qed/PricingQedTests.swift",
            ),
            (Lang::C, "src/clamp.c", "src/clamp.qed.c"),
            (Lang::Cpp, "src/clamp.cpp", "src/clamp.qed.cpp"),
        ];
        for (lang, source, spec) in cases {
            assert_eq!(spec_path(lang, source), spec, "{source}");
            assert!(is_spec_path(lang, spec), "{spec}");
            assert!(!is_spec_path(lang, source), "{source}");
            assert_eq!(source_path(lang, spec).as_deref(), Some(source), "{spec}");
        }
    }

    #[test]
    fn markers_parse() {
        let src = r#"package p
// qedseal: runs=300 t4=Clamp
// qedseal: property Clamp "stays in range" args=int(0..9), bool
func TestQedClampRange(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {})
}

// qedseal: proof Clamp
func proof() {}
// qedseal: t5 Clamp args=int(-10..10), bool, seq(int(0..9), 4) requires=a0 <= 5
"#;
        let s = parse_native(Lang::Go, "p/c_qed_test.go", src).unwrap();
        assert_eq!(s.runs, Some(300));
        assert_eq!(s.t4, vec!["Clamp"]);
        assert_eq!(s.properties.len(), 1);
        let p = &s.properties[0];
        assert_eq!(
            (p.function.as_str(), p.name.as_str(), p.line, p.end_line),
            ("Clamp", "stays in range", 3, 6)
        );
        assert!(p.text.starts_with("func TestQedClampRange"));
        assert_eq!(p.args, Some(vec![ArgType::Int(0, 9), ArgType::Bool]));
        assert_eq!(s.proofs[0].text, "func proof() {}");
        assert_eq!(
            s.t5_of("Clamp").unwrap().requires.as_deref(),
            Some("a0 <= 5")
        );
        assert_eq!(
            s.t5_of("Clamp").unwrap().args,
            vec![
                ArgType::Int(-10, 10),
                ArgType::Bool,
                ArgType::SeqInt {
                    lo: 0,
                    hi: 9,
                    max_len: 4
                }
            ]
        );
        let core = parse_native_spec(Lang::Go, "p/c_qed_test.go", src).unwrap();
        assert_eq!(core.functions["Clamp"].len(), 1);
        assert_eq!(core.t5, vec!["Clamp"]);
    }

    #[test]
    fn bad_markers_are_spec_errors() {
        for bad in [
            "# qedseal: property clamp no-quotes",
            "# qedseal: t5 clamp args=float",
            "# qedseal: runs=lots",
            "# qedseal: whatever",
        ] {
            assert!(
                parse_native(Lang::Ruby, "x_qed_test.rb", bad).is_err(),
                "{bad}"
            );
        }
    }
}

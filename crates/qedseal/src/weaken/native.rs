//! Weakening facts for the languages served by built-in adapters, from one
//! table per language: which functions or calls are tests, how a test is
//! skipped, which assertions are strong or weak, and which comments or
//! constructs suppress a linter or escape the type checker.

use super::{
    Assertion, Facts, NumRuns, Occurrence, Property, TestCase, collapse, normalize, truncate,
};
use crate::core::errors::QedResult;
use crate::core::syntax::{self, Lang, start_line, text, walk};
use crate::spec::native::parse_native;
use regex::Regex;
use tree_sitter::Node;

/// Strong assertions pin a value; weak ones only check that something
/// happened (`assertTrue`, `NotNil`, `be_truthy`).
struct Table {
    strong: &'static [&'static str],
    weak: &'static [&'static str],
    suppress: &'static [&'static str],
    escape: &'static [&'static str],
}

fn table(lang: Lang) -> Table {
    match lang {
        Lang::Go => Table {
            strong: &[
                r"\bt\.(Error|Errorf|Fatal|Fatalf|Fail|FailNow)\(",
                r"\b(assert|require)\.(Equal|EqualValues|Exactly|ElementsMatch|Len|Contains|InDelta|ErrorIs|ErrorContains|EqualError|Panics|PanicsWithValue|Subset|JSONEq|Greater|Less|GreaterOrEqual|LessOrEqual)\(",
            ],
            weak: &[
                r"\b(assert|require)\.(NotNil|True|False|NoError|NotEmpty|Error|NotPanics|NotZero)\(",
            ],
            suppress: &[r"//\s*nolint", r"//lint:ignore"],
            escape: &[
                r"interface\{\}",
                r"\bunsafe\.Pointer\b",
                r"[\(,]\s*\w+\s+any\b",
                r"\[\]any\b",
            ],
        },
        Lang::Rust => Table {
            strong: &[
                r"\b(prop_)?assert_(eq|ne)!",
                r"\bassert_matches!",
                r"\bshould_panic\(expected",
            ],
            weak: &[r"\b(prop_)?assert!\(", r"\bdebug_assert!\("],
            suppress: &[r"#!?\[allow\(", r"#!?\[expect\("],
            escape: &[r"\bunsafe\s*\{", r"\bunsafe\s+fn\b", r"\btransmute\b"],
        },
        Lang::Java | Lang::Kotlin => Table {
            strong: &[
                r"\bassert(Equals|ArrayEquals|Same|NotSame|Throws|ThrowsExactly|IterableEquals|LinesMatch|NotEquals)\(",
                r"\.(isEqualTo|containsExactly|containsExactlyInAnyOrder|hasSize|isEqualByComparingTo|isCloseTo|hasMessage|isInstanceOf|contains)\(",
                r"\bshould(Be|Equal|ContainExactly|HaveSize|Throw)\b",
                r"\bassertFailsWith\b",
            ],
            weak: &[
                r"\bassert(True|False|NotNull|DoesNotThrow)\(",
                r"\.(isNotNull|isTrue|isFalse|isNotEmpty)\(\)",
                r"\bshouldNotBe\s+null\b",
            ],
            suppress: &[
                r"@SuppressWarnings\b",
                r"@Suppress\(",
                r"@file:Suppress",
                r"NOSONAR",
                r"ktlint-disable",
                r"detekt:disable",
            ],
            escape: &[
                r"!!",
                r"\bas\s+Any\b",
                r"\(\s*Object\s*\)",
                r"@UnsafeVariance",
            ],
        },
        Lang::CSharp => Table {
            strong: &[
                r"\bAssert\.(Equal|StrictEqual|NotEqual|Throws|ThrowsAsync|Contains|DoesNotContain|AreEqual|AreNotEqual|Single|Empty|InRange|Same|IsType)\b",
                r"\.Should\(\)\.(Be|BeEquivalentTo|Equal|Contain|HaveCount|Throw)\(",
                r"\bAssert\.That\(.*Is\.EqualTo",
            ],
            weak: &[
                r"\bAssert\.(True|False|NotNull|IsTrue|IsFalse|IsNotNull|NotEmpty|Pass)\b",
                r"\.Should\(\)\.(NotBeNull|BeTrue|BeFalse|NotBeEmpty|NotThrow)\(",
            ],
            suppress: &[
                r"#pragma\s+warning\s+disable",
                r"\[SuppressMessage",
                r"#nullable\s+disable",
            ],
            escape: &[r"\bdynamic\b", r"\bunsafe\b"],
        },
        Lang::Php => Table {
            strong: &[
                r"\bassert(Same|Equals|Count|Contains|StringContainsString|EqualsCanonicalizing|EqualsWithDelta|InstanceOf|MatchesRegularExpression|ArrayHasKey|NotSame|NotEquals)\(",
                r"\bexpectException(Message)?\(",
                r"->toBe\(|->toEqual\(|->toHaveCount\(",
            ],
            weak: &[
                r"\bassert(True|False|NotNull|NotEmpty|IsInt|IsString|IsArray|IsBool)\(",
                r"->toBeTruthy\(|->not->toBeNull\(",
            ],
            suppress: &[
                r"@phpstan-ignore",
                r"@psalm-suppress",
                r"phpcs:ignore",
                r"phpcs:disable",
                r"@codingStandardsIgnore",
            ],
            escape: &[r"\bmixed\b"],
        },
        Lang::Ruby => Table {
            strong: &[
                r"\.(to|not_to|to_not)\s+(eq|eql|equal|match|contain_exactly|match_array|include|have_attributes|be\s*(==|<|>|<=|>=)|raise_error\s*\(\s*\w)",
                r"\bassert_(equal|raises|includes|in_delta|match|operator|predicate|same|instance_of|kind_of|empty)\b",
                r"\brefute_(equal|includes|match)\b",
            ],
            weak: &[
                r"\.(to|not_to|to_not)\s+(be_truthy|be_falsey|be_nil|be_present|raise_error\s*$|raise_error\s*(\}|do))",
                r"\bassert\s*\(?\s*\w",
                r"\b(assert_not_nil|refute_nil)\b",
            ],
            suppress: &[
                r"rubocop:(disable|todo)",
                r"standard:disable",
                r"steep:ignore",
            ],
            escape: &[r"\bT\.(untyped|unsafe)\b", r"#\s*typed:\s*(false|ignore)"],
        },
        Lang::C | Lang::Cpp => Table {
            strong: &[
                r"\bTEST_ASSERT_\w*(EQUAL|WITHIN|GREATER|LESS)\w*\s*\(",
                r"\bck_assert_\w+\s*\(",
                r"\bBOOST_(CHECK|REQUIRE|TEST)(_EQUAL|_NE|_CLOSE|_THROW)?\s*\(",
                r"\bassert\s*\(.*(==|!=|<|>)",
                r"(?i)\b\w*(expect|assert|check)\w*_(eq|equals?|ne|streq)\w*\s*\(",
                r"\b(EXPECT|ASSERT)_(EQ|NE|LT|LE|GT|GE|STREQ|STRNE|DOUBLE_EQ|FLOAT_EQ|NEAR|THROW|THAT)\b",
                r"\bREQUIRE\s*\(.*(==|!=|<|>)",
                r"\bCHECK\s*\(.*(==|!=|<|>)",
                r"\bqed_expect_eq\b",
            ],
            weak: &[
                r"\b(EXPECT|ASSERT)_(TRUE|FALSE|NO_THROW|ANY_THROW)\b",
                r"\bassert\s*\(",
                r"\bREQUIRE\s*\(\s*\w+\s*\)",
            ],
            suppress: &[
                r"NOLINT",
                r"#pragma\s+(GCC|clang)\s+diagnostic\s+ignored",
                r"\[\[maybe_unused\]\]",
            ],
            escape: &[
                r"\breinterpret_cast\b",
                r"\bconst_cast\b",
                r"\(\s*void\s*\*\s*\)",
            ],
        },
        Lang::Scala => Table {
            strong: &[
                r"\b(assertEquals|assertNotEquals|assertNoDiff|interceptMessage)\b",
                r"\bassert\s*\(.*(==|!=|<=|>=|<|>)",
                r"\bassertResult\b",
                r"\bassertThrows\b",
                r"\bshould\s+(be|equal|contain|have)\b",
                r"\bshouldBe\b",
                r"\bintercept\[",
            ],
            weak: &[
                r"\bassert\s*\(\s*[\w.]+\s*\)",
                r"\bshould\s+not\s+be\s+null\b",
            ],
            suppress: &[
                r"@nowarn",
                r"scalastyle:off",
                r"@SuppressWarnings",
                r"scalafix:off",
            ],
            escape: &[r"\.asInstanceOf\[", r":\s*Any\b"],
        },
        Lang::Swift => Table {
            strong: &[
                r"\bXCTAssert(Equal|NotEqual|Identical|ThrowsError|GreaterThan|LessThan|EqualWithAccuracy)\(",
                r"#expect\s*\(.*(==|!=|<|>)",
                r"#expect\s*\(\s*throws",
            ],
            weak: &[
                r"\bXCTAssert(True|False|NotNil|Nil|NoThrow)?\(",
                r"#expect\s*\(\s*[\w.]+\s*\)",
                r"#require\(",
            ],
            suppress: &[r"swiftlint:disable"],
            escape: &[
                r"\bas!",
                r"\btry!",
                r"\bunsafeBitCast\b",
                r"\bUnsafe(Mutable)?(Raw)?Pointer\b",
            ],
        },
        Lang::Dart => Table {
            strong: &[
                r"\bexpect\s*\(.*,\s*(equals|orderedEquals|unorderedEquals|throwsA|contains|hasLength|closeTo|greaterThan|lessThan|inInclusiveRange)\b",
                r"\bexpect\s*\(.*,\s*-?[\d'\x22\[][^,]*\)\s*;?\s*$",
            ],
            weak: &[
                r"\bexpect\s*\(.*,\s*(isNotNull|isTrue|isFalse|anything|returnsNormally|isNotEmpty|isA<)",
            ],
            suppress: &[r"//\s*ignore(_for_file)?:"],
            escape: &[r"\bdynamic\b", r"\bas\s+dynamic\b"],
        },
        Lang::Elixir => Table {
            strong: &[
                r"\bassert\s+.*(==|===|!=|<=|>=|<|>|=~|\bin\b)",
                r"\bassert_raise\s+\w",
                r"\bassert_receive(d)?\s+\{",
                r"\brefute\s+.*(==|in)",
            ],
            weak: &[r"\bassert\s+[\w.?!()]+\s*$", r"\brefute\s+is_nil\b"],
            suppress: &[r"credo:disable", r"@dialyzer\s+\{?:nowarn"],
            escape: &[r"::\s*any\(\)", r"::\s*term\(\)"],
        },
        Lang::TypeScript | Lang::Python => Table {
            strong: &[],
            weak: &[],
            suppress: &[],
            escape: &[],
        },
    }
}

fn compile(patterns: &[&str]) -> Vec<Regex> {
    patterns
        .iter()
        .map(|p| Regex::new(p).expect("weakening pattern"))
        .collect()
}

/// A test unit: a test function or a test-DSL call.
struct Unit {
    key: String,
    start: usize,
    end: usize,
    line: u32,
    skip: Option<String>,
}

/// The source with every comment blanked out (same length, same lines), so a
/// commented-out test or assertion does not count as one.
fn without_comments(root: Node<'_>, src: &str) -> String {
    let mut spans = Vec::new();
    walk(root, |n| {
        if n.kind().contains("comment") {
            spans.push(n.byte_range());
        }
    });
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for span in spans {
        if span.start < at {
            continue;
        }
        out.push_str(&src[at..span.start]);
        for c in src[span.clone()].chars() {
            if c == '\n' {
                out.push(c);
            } else {
                out.extend(std::iter::repeat_n(' ', c.len_utf8()));
            }
        }
        at = span.end;
    }
    out.push_str(&src[at..]);
    out
}

/// The byte after the bracket that closes the one at `open`.
fn closing(src: &str, open: usize) -> Option<usize> {
    let b = src.as_bytes();
    let (o, c) = match b.get(open)? {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let (mut depth, mut i) = (0usize, open);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            x if x == o => depth += 1,
            x if x == c => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// C and C++ tests written with macros (GoogleTest, Catch2, Boost, Criterion),
/// found in the text because their bodies do not always parse as functions.
fn macro_tests(code: &str) -> Vec<Unit> {
    let head = Regex::new(
        r"(?m)^[ \t]*(TEST|TEST_F|TEST_P|TYPED_TEST|TYPED_TEST_P|TEST_CASE|TEST_CASE_METHOD|SCENARIO|BOOST_AUTO_TEST_CASE|Test)[ \t]*\(",
    )
    .expect("regex");
    let catch_skip = Regex::new(r"(?m)^\s*SKIP\s*\(").expect("regex");
    let mut out = Vec::new();
    for m in head.find_iter(code) {
        let open = m.end() - 1;
        let Some(args_end) = closing(code, open) else {
            continue;
        };
        let brace = args_end + (code[args_end..].len() - code[args_end..].trim_start().len());
        if code.as_bytes().get(brace) != Some(&b'{') {
            continue;
        }
        let Some(end) = closing(code, brace) else {
            continue;
        };
        let args = collapse(&code[open + 1..args_end - 1]);
        let body = &code[brace..end];
        let skip = if args.contains("DISABLED_") {
            Some("DISABLED_")
        } else if args.contains("[.") {
            Some("a hidden tag")
        } else if body.contains("GTEST_SKIP") {
            Some("GTEST_SKIP")
        } else {
            catch_skip.is_match(body).then_some("SKIP")
        };
        // The name alone, so hiding or disabling a test is not a rename.
        let key = match args.find('"') {
            Some(q) => args[q + 1..].split('"').next().unwrap_or("").to_string(),
            None => args.replace("DISABLED_", ""),
        };
        out.push(Unit {
            key,
            start: m.start(),
            end,
            line: code[..m.end()].matches('\n').count() as u32 + 1,
            skip: skip.map(String::from),
        });
    }
    out
}

/// A skip that comes from around the test: a disabled class, a skipped group,
/// a module tag, or a preprocessor block that is never compiled.
fn container_skip(lang: Lang, node: Node<'_>, src: &str) -> Option<String> {
    if lang == Lang::Elixir
        && let Some(m) = Regex::new(r"@moduletag\s+(:skip\b|skip:)")
            .expect("regex")
            .find(src)
    {
        return Some(m.as_str().to_string());
    }
    let describe_tag = Regex::new(r"@describetag\s+(:skip\b|skip:)").expect("regex");
    let mut cur = node.parent();
    while let Some(p) = cur {
        cur = p.parent();
        let t = text(p, src);
        if p.kind().starts_with("preproc_if") {
            let first = t.lines().next().unwrap_or("").trim();
            if matches!(first, "#if 0" | "#if false" | "#if FALSE") {
                return Some(first.to_string());
            }
            continue;
        }
        let found = match lang {
            Lang::Java | Lang::Kotlin | Lang::CSharp if p.child_by_field_name("name").is_some() => {
                has_annotation(&header(p, src), DISABLED)
            }
            Lang::Rust if p.kind() == "mod_item" => cfg_gate(&header(p, src)),
            Lang::Swift if p.child_by_field_name("name").is_some() => header(p, src)
                .contains(".disabled")
                .then(|| ".disabled".to_string()),
            Lang::Ruby if p.kind() == "call" => {
                let own = t.lines().next().unwrap_or("");
                match call_name(p, src) {
                    Some(c @ ("xdescribe" | "xcontext" | "xfeature")) => Some(c.to_string()),
                    Some("describe" | "context" | "feature")
                        if own.contains(":skip") || own.contains("skip:") =>
                    {
                        Some("skip on the group".to_string())
                    }
                    _ if own.contains("RSpec.xdescribe") => Some("xdescribe".to_string()),
                    _ => None,
                }
            }
            Lang::Dart if t.trim_start().starts_with("group(") => trailing_skip(t),
            Lang::Php if t.trim_start().starts_with("describe(") => chained_skip(t),
            Lang::Elixir if t.trim_start().starts_with("describe ") => {
                describe_tag.find(t).map(|m| m.as_str().to_string())
            }
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// `skip` or `pending` called as a statement, not a local variable of that name.
const RUBY_SKIP: &str = r#"(?m)^\s*(skip|pending)(\s*$|\s*\(|\s+["']|\s+(if|unless)\b|\s+#)"#;

/// The build constraint of a Go file, in `//go:build` form without spaces.
/// `// +build a,b c` lines (Go before 1.17) say the same as `a && b || c`.
fn go_constraint(lines: &[&str]) -> Option<(u32, String)> {
    let tidy = |s: &str| s.split_whitespace().collect::<String>();
    if let Some((i, l)) = lines
        .iter()
        .enumerate()
        .find(|(_, l)| l.starts_with("//go:build "))
    {
        return Some((i as u32 + 1, tidy(&l["//go:build ".len()..])));
    }
    let old: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let rest = l.strip_prefix("// +build ")?;
            let any: Vec<String> = rest
                .split_whitespace()
                .map(|o| o.replace(',', "&&"))
                .collect();
            Some((i, any.join("||")))
        })
        .collect();
    let first = old.first()?.0 as u32 + 1;
    let all: Vec<String> = old.iter().map(|(_, e)| e.clone()).collect();
    Some((
        first,
        match all.as_slice() {
            [one] => one.clone(),
            many => many
                .iter()
                .map(|e| {
                    if e.contains("||") {
                        format!("({e})")
                    } else {
                        e.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join("&&"),
        },
    ))
}

/// Does a build constraint let the file compile everywhere `base` did? True
/// for the same constraint and for one that only adds alternatives.
pub(super) fn constraint_widened(base: &str, head: &str) -> bool {
    if base == head {
        return true;
    }
    if base.contains('(') || head.contains('(') {
        return false;
    }
    let head: Vec<&str> = head.split("||").collect();
    base.split("||").all(|b| head.contains(&b))
}

/// Source lines with a wrapped call or comparison joined to its first line, so
/// a formatter breaking `assert(` over lines changes nothing.
fn logical_lines(code: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    let mut open = 0;
    for (i, line) in code.lines().enumerate() {
        match out.last_mut() {
            Some((_, last)) if open > 0 && open < 12 => {
                last.push(' ');
                last.push_str(line.trim());
                open += 1;
            }
            _ => {
                out.push((i as u32, line.to_string()));
                open = 1;
            }
        }
        let continues = out.last().is_some_and(|(_, l)| {
            let l = l.trim_end();
            ["(", ",", "==", "!=", "&&", "||", "<", ">", "<=", ">="]
                .iter()
                .any(|e| l.ends_with(e))
        });
        if !continues {
            open = 0;
        }
    }
    out
}

/// What a plain C or C++ test program asserts outside test macros: its code
/// with function signatures, declarations, macro tests and `#if 0` blocks
/// blanked. It counts as one test, so moving an assertion between functions
/// or renaming a helper is not a weakening.
fn plain_c_code(root: Node<'_>, src: &str, code: &str, macros: &[Unit]) -> String {
    let mut blank: Vec<std::ops::Range<usize>> = macros.iter().map(|u| u.start..u.end).collect();
    walk(root, |n| match n.kind() {
        "function_definition" => {
            let end = n
                .child_by_field_name("body")
                .map_or(n.end_byte(), |b| b.start_byte());
            blank.push(n.start_byte()..end);
        }
        "declaration" if text(n, src).trim_end().ends_with(");") && !text(n, src).contains('=') => {
            blank.push(n.byte_range());
        }
        "preproc_def" | "preproc_function_def" => blank.push(n.byte_range()),
        k if k.starts_with("preproc_if")
            && matches!(
                text(n, src).lines().next().unwrap_or("").trim(),
                "#if 0" | "#if false" | "#if FALSE"
            ) =>
        {
            blank.push(n.byte_range());
        }
        _ => {}
    });
    let mut out = String::with_capacity(code.len());
    for (i, c) in code.char_indices() {
        if c != '\n' && blank.iter().any(|r| r.contains(&i)) {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// JUnit, NUnit and MSTest annotations that keep a test or class from running.
const DISABLED: &[&str] = &["Disabled\\w*", "Ignore", "Enabled(?:If|On|For)\\w*"];

/// A `#[cfg(...)]` other than `cfg(test)`: the tests under it may never compile.
fn cfg_gate(header: &str) -> Option<String> {
    Regex::new(r"#\[cfg\(([^\]]*)\)\]")
        .expect("regex")
        .captures_iter(header)
        .map(|c| c[1].trim().to_string())
        .find(|c| {
            // `any(test, kani)` still compiles in a test build.
            let any = c.strip_prefix("any(").and_then(|r| r.strip_suffix(')'));
            c != "test" && !any.is_some_and(|a| a.split(',').any(|p| p.trim() == "test"))
        })
        .map(|c| format!("#[cfg({c})]"))
}

/// Dart's `skip:` argument after a test's or group's closure.
fn trailing_skip(t: &str) -> Option<String> {
    Regex::new(r"\}\s*,[^{}]*\bskip\s*:\s*(true|['\x22])[^{}]*\)\s*;?\s*$")
        .expect("regex")
        .is_match(t)
        .then(|| "skip:".to_string())
}

/// Pest's `->skip()` or `->todo()` chained on a test or group.
fn chained_skip(t: &str) -> Option<String> {
    Regex::new(r"->\s*(skip\w*|todo)\s*\([^{}]*\)[^{}]*;?\s*$")
        .expect("regex")
        .captures(t)
        .map(|c| format!("->{}()", &c[1]))
}

/// The source text from a node's start to its name (annotations, attributes
/// and modifiers), plus any attribute siblings just before it.
fn header(node: Node<'_>, src: &str) -> String {
    let mut out = String::new();
    let mut prev = node.prev_named_sibling();
    let mut before = Vec::new();
    while let Some(p) = prev {
        if matches!(
            p.kind(),
            "attribute_item" | "attribute_list" | "annotation" | "marker_annotation" | "attribute"
        ) {
            before.push(text(p, src).to_string());
            prev = p.prev_named_sibling();
        } else {
            break;
        }
    }
    before.reverse();
    out.push_str(&before.join("\n"));
    let end = node
        .child_by_field_name("name")
        .map(|n| n.start_byte())
        .unwrap_or_else(|| node.start_byte() + text(node, src).find('{').unwrap_or(0));
    out.push('\n');
    out.push_str(&src[node.start_byte()..end.max(node.start_byte())]);
    out
}

fn has_annotation(header: &str, names: &[&str]) -> Option<String> {
    names.iter().find_map(|n| {
        let re = Regex::new(&format!(r"[@\[,(]\s*(?:\w+\.)*({n})\b")).ok()?;
        re.captures(header).map(|c| c[1].to_string())
    })
}

/// The first string literal argument of a call, unquoted.
fn first_string(node: Node<'_>, src: &str) -> Option<String> {
    let mut found = None;
    walk(node, |n| {
        if found.is_none() && n.kind().contains("string") && !n.kind().contains("content") {
            let t = text(n, src).trim();
            if t.len() >= 2 {
                found = Some(
                    t.trim_matches(|c| c == '"' || c == '\'' || c == '`')
                        .to_string(),
                );
            }
        }
    });
    found
}

/// The identifier a DSL call starts with: `it "x" do`, `test("x") {...}`.
fn call_name<'s>(node: Node<'_>, src: &'s str) -> Option<&'s str> {
    let f = node
        .child_by_field_name("method")
        .or_else(|| node.child_by_field_name("target"))
        .or_else(|| node.child_by_field_name("function"))
        .or_else(|| node.named_child(0))?;
    (matches!(f.kind(), "identifier" | "simple_identifier")).then(|| text(f, src))
}

fn units(lang: Lang, root: Node<'_>, src: &str, code: &str) -> Vec<Unit> {
    let mut out = Vec::new();
    if matches!(lang, Lang::C | Lang::Cpp) {
        out = macro_tests(code);
    }
    walk(root, |n| {
        let kind = n.kind();
        let name = n
            .child_by_field_name("name")
            .map(|c| text(c, src).to_string())
            .unwrap_or_default();
        let body = text(n, src);
        let unit = match (lang, kind) {
            (Lang::Go, "function_declaration")
                if (name.starts_with("Test") || name.starts_with("Fuzz")) =>
            {
                let skip = Regex::new(r"\bt\.Skip(Now|f)?\(")
                    .unwrap()
                    .find(body)
                    .map(|m| m.as_str().trim_end_matches('(').to_string());
                Some((name, skip))
            }
            (Lang::Rust, "function_item") => {
                let h = header(n, src);
                has_annotation(&format!("[{h}"), &["test", "tokio::test", "rstest"]).map(|_| {
                    let skip = has_annotation(&format!("[{h}"), &["ignore"])
                        .map(|_| "#[ignore]".to_string())
                        .or_else(|| cfg_gate(&h));
                    (name, skip)
                })
            }
            (Lang::Java, "method_declaration") | (Lang::Kotlin, "function_declaration") => {
                let h = header(n, src);
                has_annotation(
                    &h,
                    &[
                        "Test",
                        "ParameterizedTest",
                        "RepeatedTest",
                        "Property",
                        "Example",
                        "TestFactory",
                        "TestTemplate",
                    ],
                )
                .map(|_| (name, has_annotation(&h, DISABLED).map(|a| format!("@{a}"))))
            }
            (Lang::CSharp, "method_declaration") => {
                let h = header(n, src);
                has_annotation(
                    &h,
                    &[
                        "Fact",
                        "Theory",
                        "Test",
                        "TestCase",
                        "TestMethod",
                        "Property",
                    ],
                )
                .map(|_| {
                    let skip = if Regex::new(r"Skip\s*=").unwrap().is_match(&h) {
                        Some("Skip =".into())
                    } else {
                        has_annotation(&h, &["Ignore"]).map(|_| "[Ignore]".into())
                    };
                    (name, skip)
                })
            }
            (Lang::Php, "method_declaration") => {
                let h = header(n, src);
                (name.starts_with("test") || h.contains("#[Test]")).then(|| {
                    let skip = Regex::new(r"markTest(Skipped|Incomplete)\(")
                        .unwrap()
                        .find(body)
                        .map(|m| m.as_str().trim_end_matches('(').to_string());
                    (name, skip)
                })
            }
            (Lang::Php, "expression_statement") => {
                Regex::new(r#"^\s*(?:it|test)\s*\(\s*(?:'([^']*)'|"([^"]*)")"#)
                    .unwrap()
                    .captures(body)
                    .map(|c| {
                        let title = c.get(1).or(c.get(2)).map_or("", |m| m.as_str());
                        (title.to_string(), chained_skip(body))
                    })
            }
            (Lang::Ruby, "method") if name.starts_with("test_") => {
                let skip = Regex::new(RUBY_SKIP)
                    .unwrap()
                    .is_match(body)
                    .then(|| "skip".to_string());
                Some((name, skip))
            }
            (Lang::Ruby, "call") => match call_name(n, src) {
                Some(
                    c @ ("it" | "specify" | "example" | "scenario" | "test" | "xit" | "xspecify"
                    | "xexample" | "pending"),
                ) => {
                    let skip = c.starts_with('x')
                        || c == "pending"
                        || body
                            .lines()
                            .next()
                            .is_some_and(|l| l.contains(":skip") || l.contains("skip:"))
                        || Regex::new(RUBY_SKIP).unwrap().is_match(body);
                    first_string(n, src).map(|t| (t, skip.then(|| c.to_string())))
                }
                _ => None,
            },
            // FlatSpec and WordSpec: `"clamp" should "stay in range" in { ... }`.
            (Lang::Scala, "infix_expression") => Regex::new(r"^([^{]*?)\s(in|ignore)\s*\{")
                .unwrap()
                .captures(body)
                .map(|c| {
                    let skip = (&c[2] == "ignore")
                        .then(|| "ignore".to_string())
                        .or_else(|| {
                            Regex::new(r"(?m)^\s*(pending|cancel\()")
                                .unwrap()
                                .is_match(body)
                                .then(|| "pending".to_string())
                        });
                    (collapse(&c[1]), skip)
                }),
            (Lang::Scala, "call_expression") => {
                // `test("name") { body }`: an outer call whose function is `test("name")`.
                let inner = n.named_child(0).filter(|c| c.kind() == "call_expression");
                match inner.and_then(|i| call_name(i, src).map(|c| (i, c))) {
                    Some((i, c @ ("test" | "it" | "property" | "ignore"))) => first_string(i, src)
                        .map(|t| (t, (c == "ignore").then(|| "ignore".to_string()))),
                    _ => None,
                }
            }
            (Lang::Swift, "function_declaration") => {
                let h = header(n, src);
                (name.starts_with("test") || h.contains("@Test")).then(|| {
                    let skip = if body.contains("XCTSkip") {
                        Some("XCTSkip".into())
                    } else {
                        h.contains(".disabled").then(|| ".disabled".into())
                    };
                    (name, skip)
                })
            }
            (Lang::Dart, "expression_statement") => {
                Regex::new(r#"^\s*(test|testWidgets|testGoldens)\s*\(\s*['"]([^'"]*)['"]"#)
                    .unwrap()
                    .captures(body)
                    .map(|c| (c[2].to_string(), trailing_skip(body)))
            }
            (Lang::Elixir, "call") => match call_name(n, src) {
                Some("test" | "property") => first_string(n, src).map(|t| {
                    let mut skip = None;
                    let mut prev = n.prev_named_sibling();
                    while let Some(p) = prev.filter(|p| text(*p, src).starts_with("@tag")) {
                        let tag = text(p, src);
                        if tag.contains(":skip") || tag.contains("skip:") {
                            skip = Some(collapse(tag));
                        }
                        prev = p.prev_named_sibling();
                    }
                    (t, skip)
                }),
                _ => None,
            },
            _ => None,
        };
        if let Some((key, skip)) = unit {
            let span = n.byte_range();
            let inside_macro = out
                .iter()
                .any(|u: &Unit| u.start <= span.start && span.end <= u.end);
            if !inside_macro {
                out.push(Unit {
                    key,
                    start: span.start,
                    end: span.end,
                    line: start_line(n),
                    skip: skip.or_else(|| container_skip(lang, n, src)),
                });
            }
        }
    });
    if matches!(lang, Lang::C | Lang::Cpp) {
        for u in out.iter_mut().filter(|u| u.skip.is_none()) {
            u.skip = root
                .descendant_for_byte_range(u.start, u.start + 1)
                .and_then(|n| container_skip(lang, n, src));
        }
    }
    // A match inside another test belongs to the outer one.
    let spans: Vec<(usize, usize)> = out.iter().map(|u| (u.start, u.end)).collect();
    out.into_iter()
        .filter(|u| {
            !spans
                .iter()
                .any(|&(a, b)| (a, b) != (u.start, u.end) && a <= u.start && u.end <= b)
        })
        .collect()
}

/// Assertions in a test, in source order, classified by the language table.
fn assertions(lang: Lang, code: &str, base_line: u32) -> Vec<Assertion> {
    let t = table(lang);
    // A C project's own helpers (`check_same(...)`) count without a strength.
    let other: &[&str] = match lang {
        Lang::C | Lang::Cpp => &[r"(?i)\b\w*(expect|assert|check|verify|require)\w*\s*\("],
        _ => &[],
    };
    let kinds = [
        (compile(t.strong), "strong"),
        (compile(t.weak), "weak"),
        (compile(other), "other"),
    ];
    let mut out = Vec::new();
    for (i, code) in logical_lines(code) {
        let mut hits: Vec<(usize, usize, &'static str, usize)> = Vec::new();
        for (rank, (res, strength)) in kinds.iter().enumerate() {
            for re in res {
                for m in re.find_iter(&code) {
                    hits.push((m.start(), rank, strength, m.end()));
                }
            }
        }
        hits.sort();
        let mut last_end = 0;
        for (start, _, strength, end) in hits {
            if start < last_end {
                continue;
            }
            last_end = end;
            out.push(Assertion {
                matcher: format!("native-{strength}:{}", collapse(&code[start..end])),
                negated: false,
                args: Vec::new(),
                subject: collapse(code.trim()),
                line: base_line + i,
            });
        }
    }
    out
}

pub(super) fn extract(lang: Lang, source: &str, path: &str) -> QedResult<Facts> {
    let tree = syntax::parse(source, path)?;
    let root = tree.root_node();
    let lines: Vec<&str> = source.lines().collect();
    let code = without_comments(root, source);
    let code_lines: Vec<&str> = code.lines().collect();
    let mut facts = Facts::default();
    let spec = syntax::is_spec_file(path);
    if spec {
        if let Ok(s) = parse_native(lang, path, source) {
            for p in &s.properties {
                facts.properties.push(Property {
                    key: format!("{}/{}", p.function, p.name),
                    value: format!(
                        "{} args={}",
                        normalize(&p.text),
                        p.args_text.clone().unwrap_or_default()
                    ),
                    line: p.line,
                });
            }
            for (i, p) in s.proofs.iter().enumerate() {
                facts.properties.push(Property {
                    key: format!("proof {}#{}", p.function, i + 1),
                    value: normalize(&p.text),
                    line: p.line,
                });
            }
            for f in &s.t4 {
                facts.properties.push(Property {
                    key: format!("t4:{f}"),
                    value: String::new(),
                    line: 1,
                });
            }
            for t in &s.t5 {
                facts.properties.push(Property {
                    key: format!("t5:{}", t.function),
                    value: format!(
                        "args={:?} requires={}",
                        t.args,
                        t.requires.clone().unwrap_or_default()
                    ),
                    line: t.line,
                });
            }
            if let Some(runs) = s.runs {
                let line = lines
                    .iter()
                    .position(|l| l.contains("qedseal:") && l.contains("runs="))
                    .map(|i| i as u32 + 1)
                    .unwrap_or(1);
                facts.num_runs.push(NumRuns {
                    key: "runs".into(),
                    label: "runs".into(),
                    context: String::new(),
                    value: Some(runs.into()),
                    line,
                });
            }
        }
    } else {
        // Rust tests live inside source files, so every Rust file is scanned.
        let scan_tests = syntax::is_test_file(path) || lang == Lang::Rust;
        if scan_tests {
            let mut seen: std::collections::HashMap<String, usize> = Default::default();
            for u in units(lang, root, source, &code) {
                let n = seen.entry(u.key.clone()).or_insert(0);
                *n += 1;
                let key = if *n > 1 {
                    format!("{}#{n}", u.key)
                } else {
                    u.key.clone()
                };
                facts.tests.push(TestCase {
                    key,
                    line: u.line,
                    skip: u.skip,
                    assertions: assertions(lang, &code[u.start..u.end], u.line),
                });
            }
        }
    }
    if lang == Lang::Go && syntax::is_test_file(path) {
        facts.gate = go_constraint(&lines);
    }
    if matches!(lang, Lang::C | Lang::Cpp) && !spec && syntax::is_test_file(path) {
        let plain = plain_c_code(root, source, &code, &macro_tests(&code));
        facts.tests.push(TestCase {
            key: "code outside test macros".into(),
            line: 1,
            skip: None,
            assertions: assertions(lang, &plain, 1),
        });
    }
    let t = table(lang);
    let (suppress, escape) = (compile(t.suppress), compile(t.escape));
    for (i, line) in lines.iter().enumerate() {
        let occ = |snippet: &str| Occurrence {
            line: i as u32 + 1,
            line_text: line.trim().to_string(),
            snippet: truncate(&collapse(snippet), 60),
        };
        for re in &suppress {
            if let Some(m) = re.find(line) {
                facts.lint_disables.push(occ(m.as_str()));
            }
        }
        // Type escapes are code, not comments.
        let code = code_lines.get(i).copied().unwrap_or_default();
        for re in &escape {
            for m in re.find_iter(code) {
                facts.casts.push(occ(m.as_str()));
            }
        }
    }
    Ok(facts)
}

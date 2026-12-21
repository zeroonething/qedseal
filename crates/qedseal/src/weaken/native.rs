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
struct Unit<'t> {
    key: String,
    node: Node<'t>,
    skip: Option<String>,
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
        let re = Regex::new(&format!(r"[@\[,(]\s*(\w+\.)*{n}\b")).ok()?;
        re.is_match(header).then(|| (*n).to_string())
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

fn units<'t>(lang: Lang, root: Node<'t>, src: &str) -> Vec<Unit<'t>> {
    let mut out = Vec::new();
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
                    let skip =
                        has_annotation(&format!("[{h}"), &["ignore"]).map(|_| "#[ignore]".into());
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
                .map(|_| {
                    (
                        name,
                        has_annotation(&h, &["Disabled", "Ignore"]).map(|a| format!("@{a}")),
                    )
                })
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
            (Lang::Ruby, "method") if name.starts_with("test_") => {
                let skip = Regex::new(r"^\s*(skip|pending)\b")
                    .unwrap()
                    .is_match(body.lines().nth(1).unwrap_or(""))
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
                        || body.contains(":skip")
                        || body.contains("skip:");
                    first_string(n, src).map(|t| (t, skip.then(|| c.to_string())))
                }
                _ => None,
            },
            (Lang::C | Lang::Cpp, "function_definition") => {
                let head = body.split('{').next().unwrap_or("");
                Regex::new(r"^\s*(TEST|TEST_F|TEST_P|TYPED_TEST|TEST_CASE|SCENARIO)\s*\(([^)]*)\)")
                    .unwrap()
                    .captures(head)
                    .map(|c| {
                        let args = c[2].trim().to_string();
                        let skip = (args.contains("DISABLED_") || body.contains("GTEST_SKIP"))
                            .then(|| {
                                if args.contains("DISABLED_") {
                                    "DISABLED_"
                                } else {
                                    "GTEST_SKIP"
                                }
                                .to_string()
                            });
                        (args, skip)
                    })
            }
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
                    .map(|c| {
                        let skip = Regex::new(r"\bskip\s*:\s*(true|['\x22])")
                            .unwrap()
                            .is_match(body)
                            .then(|| "skip:".to_string());
                        (c[2].to_string(), skip)
                    })
            }
            (Lang::Elixir, "call") => match call_name(n, src) {
                Some("test" | "property") => first_string(n, src).map(|t| {
                    let skip = n
                        .prev_named_sibling()
                        .map(|p| text(p, src))
                        .filter(|p| p.contains("@tag :skip") || p.contains("@tag skip: true"))
                        .map(|_| "@tag :skip".to_string());
                    (t, skip)
                }),
                _ => None,
            },
            _ => None,
        };
        if let Some((key, skip)) = unit {
            out.push(Unit { key, node: n, skip });
        }
    });
    // Nested matches (a call inside another test) keep only the outermost.
    let spans: Vec<(usize, usize)> = out
        .iter()
        .map(|u| (u.node.start_byte(), u.node.end_byte()))
        .collect();
    out.into_iter()
        .filter(|u| {
            !spans.iter().any(|&(a, b)| {
                (a, b) != (u.node.start_byte(), u.node.end_byte())
                    && a <= u.node.start_byte()
                    && u.node.end_byte() <= b
            })
        })
        .collect()
}

/// Assertions in a test, in source order, classified by the language table.
fn assertions(lang: Lang, node: Node<'_>, src: &str) -> Vec<Assertion> {
    let t = table(lang);
    let (strong, weak) = (compile(t.strong), compile(t.weak));
    let base_line = start_line(node);
    let mut out = Vec::new();
    for (i, line) in text(node, src).lines().enumerate() {
        let code = strip_comment(lang, line);
        let mut hits: Vec<(usize, usize, &'static str, String)> = Vec::new();
        for (res, strength) in [(&strong, "strong"), (&weak, "weak")] {
            for re in res {
                for m in re.find_iter(code) {
                    hits.push((m.start(), m.end(), strength, m.as_str().to_string()));
                }
            }
        }
        hits.sort_by_key(|h| (h.0, h.2 != "strong"));
        let mut last_end = 0;
        for (start, end, strength, matched) in hits {
            if start < last_end {
                continue;
            }
            last_end = end;
            out.push(Assertion {
                matcher: format!("native-{strength}:{}", collapse(&matched)),
                negated: false,
                args: Vec::new(),
                subject: collapse(code.trim()),
                line: base_line + i as u32,
            });
        }
    }
    out
}

fn strip_comment(lang: Lang, line: &str) -> &str {
    let c = lang.comment();
    match line.find(c) {
        Some(i) if !line[..i].contains('"') => &line[..i],
        _ => line,
    }
}

pub(super) fn extract(lang: Lang, source: &str, path: &str) -> QedResult<Facts> {
    let tree = syntax::parse(source, path)?;
    let root = tree.root_node();
    let lines: Vec<&str> = source.lines().collect();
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
                    value: t.requires.clone().unwrap_or_default(),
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
            for u in units(lang, root, source) {
                let n = seen.entry(u.key.clone()).or_insert(0);
                *n += 1;
                let key = if *n > 1 {
                    format!("{}#{n}", u.key)
                } else {
                    u.key.clone()
                };
                facts.tests.push(TestCase {
                    key,
                    line: start_line(u.node),
                    skip: u.skip,
                    assertions: assertions(lang, u.node, source),
                });
            }
        }
    }
    let t = table(lang);
    let (suppress, escape) = (compile(t.suppress), compile(t.escape));
    let comment = lang.comment();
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
        let trimmed = line.trim_start();
        if trimmed.starts_with(comment) || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        let code = strip_comment(lang, line);
        for re in &escape {
            for m in re.find_iter(code) {
                facts.casts.push(occ(m.as_str()));
            }
        }
    }
    Ok(facts)
}

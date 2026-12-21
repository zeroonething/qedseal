//! QEDseal's mutation engine for the built-in adapters: one engine for every
//! language, so a mutation score means the same thing in Go and in Ruby.
//!
//! Tree-sitter finds mutation sites only inside the function's own lines:
//! relational, equality, arithmetic and logical operators, negations, boolean
//! literals and integer literals. Mutants are picked deterministically from the
//! run seed up to a cap; each is written into a temporary copy of the
//! repository and the approved properties and the project's tests run against
//! it. A mutant that does not compile is unviable and left out of the score; one
//! the checks catch (a failure or a timeout) is killed; one they miss survived.

use super::{Cx, Run, Toolchain, output_tail, step};
use crate::core::syntax::{self, Lang};
use crate::core::types::{FunctionRef, RunCommand, StepResult, Tier, Verdict};
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};
use tree_sitter::Node;

/// Default cap on mutants per function (`adapterConfig.mutationMaxMutants`).
pub const DEFAULT_MAX_MUTANTS: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutant {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub line: u32,
    pub from: String,
}

impl Mutant {
    pub fn describe(&self) -> String {
        if self.replacement.is_empty() {
            format!("line {}: removed `{}`", self.line, self.from)
        } else {
            format!(
                "line {}: `{}` -> `{}`",
                self.line, self.from, self.replacement
            )
        }
    }
}

fn swap(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => "<=",
        "<=" => "<",
        ">" => ">=",
        ">=" => ">",
        "==" => "!=",
        "!=" => "==",
        "===" => "!==",
        "!==" => "===",
        "+" => "-",
        "-" => "+",
        "*" => "/",
        "/" => "*",
        "%" => "*",
        "&&" => "||",
        "||" => "&&",
        "and" => "or",
        "or" => "and",
        _ => return None,
    })
}

/// Inside a comment, a string, a type or an attribute: not code to mutate.
fn excluded(node: Node<'_>) -> bool {
    let mut cur = Some(node);
    while let Some(n) = cur {
        let k = n.kind();
        if k.contains("comment")
            || k.contains("string")
            || k.contains("char")
            || k.contains("type_arguments")
            || k.contains("type_parameters")
            || k.contains("generic")
            || k.contains("template_argument")
            || k.contains("attribute")
            || k.contains("annotation")
            || k == "user_type"
        {
            return true;
        }
        cur = n.parent();
    }
    false
}

/// Mutation sites in `source` (a file in `lang`) on lines `start..=end`.
pub fn sites(lang: Lang, source: &str, path: &str, start: u32, end: u32) -> Vec<Mutant> {
    let Ok(tree) = syntax::parse(source, path) else {
        return Vec::new();
    };
    let mut out: Vec<Mutant> = Vec::new();
    let text_of = |n: Node<'_>| &source[n.byte_range()];
    let (yes, no) = if lang == Lang::C {
        ("1", "0")
    } else {
        ("true", "false")
    };
    syntax::walk_all(tree.root_node(), |n| {
        // A branch condition forced true and false.
        if n.is_named()
            && let Some(c) = n.child_by_field_name("condition")
            && {
                let k = n.kind();
                k.contains("if")
                    || k.contains("while")
                    || k.contains("conditional")
                    || k.contains("ternary")
            }
        {
            let line = c.start_position().row as u32 + 1;
            if line >= start && line <= end && !excluded(c) {
                let t = text_of(c);
                let wrapped = t.starts_with('(') && t.ends_with(')');
                for v in [yes, no] {
                    if t.trim_matches(|ch| ch == '(' || ch == ')' || ch == ' ') == v {
                        continue;
                    }
                    out.push(Mutant {
                        start: c.start_byte(),
                        end: c.end_byte(),
                        replacement: if wrapped {
                            format!("({v})")
                        } else {
                            v.to_string()
                        },
                        line,
                        from: super::short_text(t),
                    });
                }
            }
        }
        // An `if` body emptied (Stryker's block-statement mutant).
        if n.is_named()
            && n.kind().contains("if")
            && lang != Lang::Elixir
            && let Some(body) = n.child_by_field_name("consequence").or_else(|| {
                n.child_by_field_name("body")
                    .filter(|b| b.kind() == "compound_statement")
            })
        {
            let empty_body = if lang == Lang::Ruby { "nil" } else { "{}" };
            let line = body.start_position().row as u32 + 1;
            let t = text_of(body);
            let empty = t.chars().filter(|c| !c.is_whitespace()).collect::<String>() == empty_body;
            if line >= start && line <= end && !empty && !excluded(body) {
                out.push(Mutant {
                    start: body.start_byte(),
                    end: body.end_byte(),
                    replacement: empty_body.into(),
                    line,
                    from: super::short_text(t),
                });
            }
        }
        // Swift's if body has no field: its `statements` emptied.
        if lang == Lang::Swift
            && n.kind() == "if_statement"
            && n.child_by_field_name("consequence").is_none()
        {
            let mut cursor = n.walk();
            if let Some(body) = n
                .named_children(&mut cursor)
                .find(|c| c.kind() == "statements")
            {
                let line = body.start_position().row as u32 + 1;
                if line >= start && line <= end && !excluded(body) {
                    out.push(Mutant {
                        start: body.start_byte(),
                        end: body.end_byte(),
                        replacement: String::new(),
                        line,
                        from: super::short_text(text_of(body)),
                    });
                }
            }
        }
        // A returned value replaced by 0 (mutmut's return-value mutant). Where
        // the type is not numeric the mutant does not compile and is unviable.
        if n.is_named()
            && (matches!(
                n.kind(),
                "return_statement" | "return_expression" | "return"
            ) || (n.kind() == "control_transfer_statement" && text_of(n).starts_with("return")))
            && n.named_child_count() == 1
            && let Some(v) = n.named_child(0).map(|v| {
                // Ruby wraps a returned value in an argument list.
                if v.kind() == "argument_list" && v.named_child_count() == 1 {
                    v.named_child(0).unwrap_or(v)
                } else {
                    v
                }
            })
            && {
                let k = v.kind();
                [
                    "identifier",
                    "variable",
                    "call",
                    "invocation",
                    "binary",
                    "expression_list",
                    "member_access",
                    "field_access",
                    "selector",
                    "conditional",
                    "ternary",
                ]
                .iter()
                .any(|w| k.contains(w))
            }
        {
            let line = v.start_position().row as u32 + 1;
            let t = text_of(v);
            if line >= start && line <= end && t.trim() != "0" && !excluded(v) {
                out.push(Mutant {
                    start: v.start_byte(),
                    end: v.end_byte(),
                    replacement: "0".into(),
                    line,
                    from: super::short_text(t),
                });
            }
        }
        if n.child_count() != 0 {
            return;
        }
        let line = n.start_position().row as u32 + 1;
        if line < start || line > end || excluded(n) {
            return;
        }
        let t = text_of(n);
        let infix = n.prev_sibling().is_some_and(|p| p.is_named())
            && n.next_sibling().is_some_and(|x| x.is_named());
        let push = |out: &mut Vec<Mutant>, replacement: String| {
            out.push(Mutant {
                start: n.start_byte(),
                end: n.end_byte(),
                replacement,
                line,
                from: t.to_string(),
            })
        };
        if let Some(to) = swap(t)
            && infix
            && !n.is_named()
        {
            // `and`/`or` are words only in Ruby, Elixir and Python-like grammars.
            if matches!(t, "and" | "or") && !matches!(lang, Lang::Ruby | Lang::Elixir) {
                return;
            }
            push(&mut out, to.to_string());
            return;
        }
        if matches!(t, "!" | "not")
            && n.prev_sibling().is_none()
            && n.next_sibling().is_some_and(|x| x.is_named())
            && n.parent().is_some_and(|p| {
                let k = p.kind();
                k.contains("unary")
                    || k.contains("prefix")
                    || k.contains("not")
                    || k.contains("negat")
            })
        {
            push(&mut out, String::new());
            return;
        }
        // min and max swapped where they are called (Stryker's method mutator).
        if let Some(to) = match t {
            "min" => Some("max"),
            "max" => Some("min"),
            "minOf" => Some("maxOf"),
            "maxOf" => Some("minOf"),
            "Min" => Some("Max"),
            "Max" => Some("Min"),
            _ => None,
        } && n.is_named()
            && n.parent().is_some_and(|p| {
                let k = p.kind();
                k.contains("call")
                    || k.contains("invocation")
                    || k.contains("selector")
                    || k.contains("member")
                    || k.contains("navigation")
                    || k.contains("field")
            })
        {
            push(&mut out, to.to_string());
            return;
        }
        if t == "true" || t == "false" {
            push(
                &mut out,
                if t == "true" { "false" } else { "true" }.to_string(),
            );
            return;
        }
        if !t.is_empty()
            && t.len() <= 9
            && t.bytes().all(|b| b.is_ascii_digit())
            && let Ok(v) = t.parse::<u64>()
        {
            push(&mut out, (v + 1).to_string());
        }
    });
    out.sort_by_key(|m| (m.start, m.replacement.clone()));
    out.dedup_by(|a, b| a.start == b.start && a.replacement == b.replacement);
    out
}

/// Up to `cap` mutants, picked from `all` by `seed` (all of them when fewer).
pub fn select(mut all: Vec<Mutant>, seed: u64, cap: usize) -> Vec<Mutant> {
    if all.len() <= cap {
        return all;
    }
    let mut rng = super::inputs::SplitMix::new(seed ^ 0x6d75_7461_6e74);
    // Fisher-Yates, then keep the first `cap` in source order.
    for i in (1..all.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        all.swap(i, j);
    }
    all.truncate(cap);
    all.sort_by_key(|m| m.start);
    all
}

pub fn apply(source: &str, m: &Mutant) -> String {
    let mut s = String::with_capacity(source.len());
    s.push_str(&source[..m.start]);
    s.push_str(&m.replacement);
    s.push_str(&source[m.end..]);
    s
}

enum Outcome {
    Killed,
    TimedOut,
    Survived,
    Unviable,
}

/// A property harness that ended with 0 before its last check.
fn early_exit(run: &Run, ws: &Path, r: &crate::core::exec::ExecResult) -> bool {
    r.exit_code == Some(0)
        && matches!(run.ran, super::Ran::Marker(_))
        && run.incomplete(ws, r).is_some()
}

/// The mutation step for `function`: mutants of its lines, checked by the
/// approved properties (`properties`) and the project's tests, in `ws`.
pub fn run(
    cx: &Cx,
    tc: &dyn Toolchain,
    ws: &Path,
    function: &FunctionRef,
    properties: &Run,
    budget: Duration,
) -> StepResult {
    let started = Instant::now();
    let threshold = cx.settings.mutation_threshold as f64;
    let cap = cx
        .cfg_u64("mutationMaxMutants")
        .map(|n| n as usize)
        .unwrap_or(DEFAULT_MAX_MUTANTS)
        .max(1);
    let lang = tc.lang();
    let file = ws.join(&function.file);
    let result =
        |verdict: Verdict, summary: String, details: serde_json::Map<String, serde_json::Value>| {
            let mut s = step(Tier::T2, "mutation", verdict, summary);
            s.details = details.into_iter().collect();
            s.command = Some(RunCommand {
                argv: vec![
                    "qedseal".into(),
                    "adapter".into(),
                    lang.id().into(),
                    "(mutation)".into(),
                ],
                cwd: ".".into(),
                timeout_ms: cx.settings.step_timeout_ms,
            });
            s.duration_ms = Some(started.elapsed().as_millis() as u64);
            s
        };
    let Ok(original) = std::fs::read_to_string(&file) else {
        return result(
            Verdict::CouldNotTell,
            format!("could not read {} in the workspace", function.file),
            Default::default(),
        );
    };
    let all = sites(
        lang,
        &original,
        &function.file,
        function.start_line,
        function.end_line,
    );
    let range = format!(
        "{}:{}-{}",
        function.file, function.start_line, function.end_line
    );
    if all.is_empty() {
        return result(
            Verdict::Skipped,
            format!(
                "no mutation sites in {range}, so mutation testing says nothing about this function"
            ),
            Default::default(),
        );
    }
    let total_sites = all.len();
    let chosen = select(all, cx.settings.seed, cap);
    let mut tests = tc.test_command_ws(cx);
    tests.env.extend(tc.ws_env(cx));
    let build = tc.build_command(cx).map(|mut b| {
        b.env.extend(tc.ws_env(cx));
        b
    });
    // Baseline: the checks must pass on the unmutated code, and their time
    // sets each mutant's time limit.
    let base_started = Instant::now();
    let checks: Vec<&Run> = if tc.tests_cover_spec() {
        vec![&tests]
    } else {
        vec![properties, &tests]
    };
    for run in checks.iter() {
        let r = run.exec(ws, budget);
        if r.exit_code != Some(0) || early_exit(run, ws, &r) {
            return result(
                Verdict::CouldNotTell,
                format!(
                    "`{}` does not pass on the unmutated code in the workspace, so mutants cannot be judged:\n{}",
                    run.argv.join(" "),
                    r.spawn_error.clone().unwrap_or_else(|| output_tail(&r, 10))
                ),
                Default::default(),
            );
        }
    }
    let baseline = base_started.elapsed();
    let per_mutant = baseline * 3 + Duration::from_secs(20);
    let mut outcomes: Vec<(Mutant, Outcome)> = Vec::new();
    let mut ran_out = false;
    for m in chosen {
        let left = budget.saturating_sub(started.elapsed());
        if left < Duration::from_secs(5) {
            ran_out = true;
            break;
        }
        if tc.coarse_timestamps() {
            std::thread::sleep(Duration::from_millis(1100));
        }
        let limit = per_mutant.min(left);
        if std::fs::write(&file, apply(&original, &m)).is_err() {
            ran_out = true;
            break;
        }
        let outcome = (|| {
            if let Some(b) = &build {
                let r = b.exec(ws, limit);
                if r.timed_out {
                    return Outcome::TimedOut;
                }
                if r.exit_code != Some(0) {
                    return Outcome::Unviable;
                }
            }
            for run in checks.iter() {
                let r = run.exec(ws, limit);
                if r.timed_out {
                    return Outcome::TimedOut;
                }
                if matches!(r.exit_code, Some(126 | 127)) {
                    return Outcome::Unviable;
                }
                if early_exit(run, ws, &r) {
                    return Outcome::Killed;
                }
                if r.exit_code != Some(0) {
                    let out = format!("{}\n{}", r.stdout, r.stderr);
                    return if tc.compile_error(&out) {
                        Outcome::Unviable
                    } else {
                        Outcome::Killed
                    };
                }
            }
            Outcome::Survived
        })();
        // Cut off by the step's budget, not by the mutant's own limit: that
        // says nothing about the mutant.
        if matches!(outcome, Outcome::TimedOut) && limit < per_mutant {
            ran_out = true;
            break;
        }
        outcomes.push((m, outcome));
    }
    let _ = std::fs::write(&file, &original);
    let count = |f: fn(&Outcome) -> bool| outcomes.iter().filter(|(_, o)| f(o)).count();
    let killed = count(|o| matches!(o, Outcome::Killed));
    let timeouts = count(|o| matches!(o, Outcome::TimedOut));
    let survived = count(|o| matches!(o, Outcome::Survived));
    let unviable = count(|o| matches!(o, Outcome::Unviable));
    let viable = killed + timeouts + survived;
    let score = if viable == 0 {
        0.0
    } else {
        (((killed + timeouts) as f64 * 10000.0 / viable as f64).round()) / 100.0
    };
    let survivors: Vec<String> = outcomes
        .iter()
        .filter(|(_, o)| matches!(o, Outcome::Survived))
        .map(|(m, _)| m.describe())
        .collect();
    let mut details = serde_json::Map::new();
    details.insert("mutationScore".into(), json!(score));
    details.insert("mutants".into(), json!(outcomes.len()));
    details.insert("sites".into(), json!(total_sites));
    details.insert("killed".into(), json!(killed));
    details.insert("timedOut".into(), json!(timeouts));
    details.insert("survived".into(), json!(survived));
    details.insert("unviable".into(), json!(unviable));
    details.insert("engine".into(), json!("qedseal"));
    if ran_out {
        return result(
            Verdict::CouldNotTell,
            format!(
                "mutation testing ran out of time after {} of the mutants in {range} (limit {}s; raise settings.stepTimeoutMs or lower adapterConfig.mutationMaxMutants)",
                outcomes.len(),
                budget.as_secs()
            ),
            details,
        );
    }
    if viable == 0 {
        return result(
            Verdict::Skipped,
            format!(
                "none of the {} mutants of {range} compiled, so mutation testing says nothing about this function",
                outcomes.len()
            ),
            details,
        );
    }
    let counted = format!(
        "mutation score {score}% for {range} ({} of {viable} viable mutants killed{})",
        killed + timeouts,
        if unviable > 0 {
            format!(", {unviable} unviable")
        } else {
            String::new()
        }
    );
    if score + 1e-9 >= threshold {
        result(
            Verdict::Accepted,
            format!("{counted} meets the threshold of {threshold}%"),
            details,
        )
    } else {
        let mut lines = vec![format!(
            "{counted} is below the threshold of {threshold}%. Survivors:"
        )];
        lines.extend(survivors.iter().take(10).map(|s| format!("  {s}")));
        result(Verdict::Refused, lines.join("\n"), details)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descs(lang: Lang, path: &str, src: &str) -> Vec<String> {
        let n = src.lines().count() as u32;
        sites(lang, src, path, 1, n)
            .iter()
            .map(|m| m.describe())
            .collect()
    }

    #[test]
    fn go_sites() {
        let src = "package p\n\n// x < y is a comment\nfunc Clamp(x, lo, hi int) int {\n\tif x < lo && !ok {\n\t\treturn lo + 1\n\t}\n\ts := \"a < b\"\n\t_ = s\n\treturn x\n}\n";
        let d = descs(Lang::Go, "p.go", src);
        assert_eq!(
            d,
            vec![
                "line 5: `x < lo && !ok` -> `false`",
                "line 5: `x < lo && !ok` -> `true`",
                "line 5: `<` -> `<=`",
                "line 5: `&&` -> `||`",
                "line 5: removed `!`",
                "line 5: `{ return lo + 1 }` -> `{}`",
                "line 6: `lo + 1` -> `0`",
                "line 6: `+` -> `-`",
                "line 6: `1` -> `2`",
                "line 10: `x` -> `0`",
            ]
        );
    }

    #[test]
    fn generics_and_types_are_not_mutated() {
        let rs = "fn f(v: Vec<i32>) -> bool { let a: [u8; 4] = [0; 4]; v.len() > 2 && true }\n";
        let d = descs(Lang::Rust, "x.rs", rs);
        assert!(d.iter().any(|m| m.contains("`>` -> `>=`")), "{d:?}");
        assert!(!d.iter().any(|m| m.contains("`<`")), "{d:?}");
        let java = "class A { boolean f(List<Integer> l) { return l.size() >= 1; } }\n";
        let d = descs(Lang::Java, "A.java", java);
        assert!(d.contains(&"line 1: `>=` -> `>`".to_string()), "{d:?}");
        assert!(!d.iter().any(|m| m.contains("`<` ->")), "{d:?}");
    }

    #[test]
    fn word_operators_in_ruby_and_elixir() {
        let ex = "defmodule M do\n  def f(a, b), do: a and not b\nend\n";
        let d = descs(Lang::Elixir, "m.ex", ex);
        assert!(d.contains(&"line 2: `and` -> `or`".to_string()), "{d:?}");
    }

    #[test]
    fn selection_is_seeded_and_capped() {
        let all: Vec<Mutant> = (0..50)
            .map(|i| Mutant {
                start: i,
                end: i + 1,
                replacement: "x".into(),
                line: 1,
                from: "y".into(),
            })
            .collect();
        let a = select(all.clone(), 1, 10);
        assert_eq!(a.len(), 10);
        assert_eq!(a, select(all.clone(), 1, 10));
        assert_ne!(a, select(all.clone(), 2, 10));
        assert!(a.windows(2).all(|w| w[0].start < w[1].start));
        assert_eq!(select(all.clone(), 1, 100).len(), 50);
    }
}

#[cfg(test)]
mod condition_tests {
    use super::*;

    #[test]
    fn conditions_in_every_language() {
        let cases: &[(Lang, &str, &str)] = &[
            (
                Lang::Go,
                "a.go",
                "package p\nfunc f(x int) int {\n\tif x < 1 {\n\t\treturn 0\n\t}\n\treturn x\n}\n",
            ),
            (
                Lang::Rust,
                "a.rs",
                "fn f(x: i64) -> i64 {\n    if x < 1 { 0 } else { x }\n}\n",
            ),
            (
                Lang::Java,
                "A.java",
                "class A {\n  int f(int x) {\n    if (x < 1) return 0;\n    return x;\n  }\n}\n",
            ),
            (
                Lang::Kotlin,
                "a.kt",
                "fun f(x: Int): Int {\n    if (x < 1) return 0\n    return x\n}\n",
            ),
            (
                Lang::CSharp,
                "a.cs",
                "class A {\n  int F(int x) {\n    if (x < 1) return 0;\n    return x;\n  }\n}\n",
            ),
            (
                Lang::Php,
                "a.php",
                "<?php\nfunction f($x) {\n    if ($x < 1) { return 0; }\n    return $x;\n}\n",
            ),
            (
                Lang::Ruby,
                "a.rb",
                "def f(x)\n  if x < 1\n    0\n  else\n    x\n  end\nend\n",
            ),
            (
                Lang::C,
                "a.c",
                "int f(int x) {\n    if (x < 1) return 0;\n    return x;\n}\n",
            ),
            (
                Lang::Cpp,
                "a.cpp",
                "int f(int x) {\n    if (x < 1) return 0;\n    return x;\n}\n",
            ),
            (
                Lang::Scala,
                "a.scala",
                "object A {\n  def f(x: Int): Int =\n    if (x < 1) 0 else x\n}\n",
            ),
            (
                Lang::Swift,
                "a.swift",
                "func f(_ x: Int) -> Int {\n    if x < 1 { return 0 }\n    return x\n}\n",
            ),
            (
                Lang::Dart,
                "a.dart",
                "int f(int x) {\n  if (x < 1) return 0;\n  return x;\n}\n",
            ),
        ];
        for (lang, path, src) in cases {
            let n = src.lines().count() as u32;
            let d: Vec<String> = sites(*lang, src, path, 1, n)
                .iter()
                .map(|m| m.describe())
                .collect();
            assert!(
                d.iter().any(|m| m.contains("-> `false`")
                    || m.contains("-> `(false)`")
                    || m.contains("-> `(0)`")),
                "{lang:?}: {d:?}"
            );
        }
    }
}

#[cfg(test)]
mod php_probe {
    use super::*;
    #[test]
    fn swift_clamp_sites() {
        let src = "func clamp(_ x: Int, _ lo: Int, _ hi: Int) -> Int {\n    if x < lo {\n        return lo\n    }\n    return min(x, hi)\n}\n";
        let d: Vec<String> = sites(Lang::Swift, src, "p.swift", 1, 6)
            .iter()
            .map(|m| m.describe())
            .collect();
        assert!(d.iter().any(|m| m.contains("`lo` -> `0`")), "{d:?}");
        assert!(d.iter().any(|m| m.contains("removed `return lo`")), "{d:?}");
    }

    #[test]
    fn php_clamp_sites() {
        let src = "<?php\nfinal class P {\n    public static function clamp(int $x, int $lo, int $hi): int\n    {\n        if ($x < $lo) {\n            return $lo;\n        }\n        return min($x, $hi);\n    }\n}\n";
        let d: Vec<String> = sites(Lang::Php, src, "p.php", 1, 10)
            .iter()
            .map(|m| m.describe())
            .collect();
        assert!(d.iter().any(|m| m.contains("`$lo` -> `0`")), "{d:?}");
        assert!(
            d.iter().any(|m| m.contains("`min($x, $hi)` -> `0`")),
            "{d:?}"
        );
        assert!(d.iter().any(|m| m.contains("-> `{}`")), "{d:?}");
        assert!(d.iter().any(|m| m.contains("`min` -> `max`")), "{d:?}");
    }
}

//! The weakening rules. See [`compare_file`] for the full list.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::syntax::{self, start_line, text, walk};
use crate::core::types::{WeakeningFinding, WeakeningKind};
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Output};
use tree_sitter::Node;

#[path = "native.rs"]
mod native;
#[path = "python.rs"]
mod python;

/// Compare one file's base and head text. `None` = file absent on that side.
///
/// Files that are neither TypeScript/JavaScript nor Python are ignored. Rules
/// (Python equivalents in [`python`]):
///
/// * Test files ([`syntax::is_test_file`]): file deleted, test removed
///   (identified by `describe` path + title), test newly skipped (`.skip`,
///   `x*`, `.todo`, `.skipIf`/`.runIf`, a skipped `describe`), a new `.only`,
///   fewer assertions in a test, a loosened matcher (see [`strength`]).
/// * Spec files ([`syntax::is_spec_file`]): file deleted, property removed,
///   property value changed (whitespace-insensitive).
/// * Every file: `numRuns` lowered or removed, more `as any` /
///   `as unknown as` casts, more `@ts-ignore`/`@ts-expect-error`/`@ts-nocheck`
///   comments, more `eslint-disable` comments.
/// * Python: pytest/unittest tests (removed, skipped by decorator, `pytestmark`
///   or `pytest.skip`/`self.skipTest`, fewer or loosened `assert`s,
///   `self.assert*` and `pytest.raises`), `*.qed.py` properties and T4 opt-ins
///   removed or changed, `num_runs`/`max_examples` lowered, more `Any`,
///   `# type: ignore` and `# noqa`/`# pylint: disable`.
/// * Dafny models (`*.qed.dfy`): file deleted, a new `assume`, `{:axiom}`,
///   `{:verify false}` or `{:extern}`.
///
/// Findings are sorted by (file, line, kind) and deduplicated.
pub fn compare_file(
    path: &str,
    base: Option<&str>,
    head: Option<&str>,
) -> QedResult<Vec<WeakeningFinding>> {
    let mut out = Vec::new();
    if is_model(path) {
        return Ok(finalize(compare_model(path, base, head)));
    }
    if syntax::Lang::of(path).is_none() {
        return Ok(out);
    }
    let spec = syntax::is_spec_file(path);
    let test = !spec && syntax::is_test_file(path);
    // Rust keeps unit tests inside source files.
    let test_rules = test || (!spec && syntax::Lang::of(path) == Some(syntax::Lang::Rust));
    match (base, head) {
        (None, None) => {}
        (Some(_), None) => {
            if spec {
                out.push(finding(
                    WeakeningKind::SpecDeleted,
                    path,
                    1,
                    "spec file was deleted".to_string(),
                ));
            } else if test {
                out.push(finding(
                    WeakeningKind::TestFileDeleted,
                    path,
                    1,
                    "test file was deleted".to_string(),
                ));
            }
        }
        (base, Some(head)) => {
            let existed = base.is_some();
            let b = match base {
                Some(src) => Facts::extract(src, path)?,
                None => Facts::default(),
            };
            let h = Facts::extract(head, path)?;
            let mut cx = Cx {
                path,
                out: &mut out,
            };
            if test_rules {
                cx.tests(&b, &h);
            }
            if existed
                && let Some((line, head)) = &h.gate
                && !b
                    .gate
                    .as_ref()
                    .is_some_and(|(_, base)| native::constraint_widened(base, head))
            {
                cx.push(
                    WeakeningKind::TestSkipped,
                    *line,
                    format!("build constraint added to a test file or narrowed: `{head}`"),
                );
            }
            if spec {
                cx.properties(&b, &h);
            }
            cx.num_runs(&b, &h);
            cx.excess(&b.casts, &h.casts, WeakeningKind::TypeEscapeAdded, |o| {
                format!("type escape added: `{}`", o.snippet)
            });
            cx.excess(
                &b.ts_directives,
                &h.ts_directives,
                WeakeningKind::TypeEscapeAdded,
                |o| format!("type-check suppression added: {}", o.snippet),
            );
            cx.excess(
                &b.lint_disables,
                &h.lint_disables,
                WeakeningKind::LintDisableAdded,
                |o| format!("lint disable added: `{}`", o.snippet),
            );
        }
    }
    Ok(finalize(out))
}

/// Run [`compare_file`] over every changed file, reading both versions with
/// `git show <ref>:<path>` in `root`.
pub fn detect(
    root: &Path,
    base: &str,
    head: &str,
    changed_files: &[String],
) -> QedResult<Vec<WeakeningFinding>> {
    verify_ref(root, base)?;
    verify_ref(root, head)?;
    let mut out = Vec::new();
    for file in changed_files {
        if syntax::Lang::of(file).is_none() && !is_model(file) {
            continue;
        }
        let b = git_show(root, base, file)?;
        let h = git_show(root, head, file)?;
        out.extend(compare_file(file, b.as_deref(), h.as_deref())?);
    }
    Ok(finalize(out))
}

fn is_model(path: &str) -> bool {
    path.ends_with(".qed.dfy")
}

/// A deleted Dafny model, or proof escapes it gained.
fn compare_model(path: &str, base: Option<&str>, head: Option<&str>) -> Vec<WeakeningFinding> {
    match (base, head) {
        (Some(_), None) => vec![finding(
            WeakeningKind::SpecDeleted,
            path,
            1,
            "Dafny model was deleted".to_string(),
        )],
        (base, Some(head)) => {
            let count = |src: &str| {
                let mut m: HashMap<&'static str, usize> = HashMap::new();
                for (_, name) in crate::ladder::dafny::proof_escapes(src) {
                    *m.entry(name).or_default() += 1;
                }
                m
            };
            let before = base.map(count).unwrap_or_default();
            let mut seen: HashMap<&'static str, usize> = HashMap::new();
            crate::ladder::dafny::proof_escapes(head)
                .into_iter()
                .filter_map(|(line, name)| {
                    let n = seen.entry(name).or_default();
                    *n += 1;
                    (*n > before.get(name).copied().unwrap_or(0)).then(|| {
                        finding(
                            WeakeningKind::ProofEscapeAdded,
                            path,
                            line,
                            format!("proof escape added to the model: `{name}`"),
                        )
                    })
                })
                .collect()
        }
        (None, None) => Vec::new(),
    }
}

/// A mutation score for the same function that dropped versus a base receipt.
pub fn mutation_score_lowered(
    file: &str,
    line: u32,
    base_score: Option<f64>,
    head_score: f64,
) -> Option<WeakeningFinding> {
    let base = base_score?;
    (head_score + 1e-9 < base).then(|| {
        finding(
            WeakeningKind::MutationScoreLowered,
            file,
            line,
            format!("mutation score dropped from {base} to {head_score}"),
        )
    })
}

// ---------------------------------------------------------------------------
// Matcher strength: the one rule table for "loosened" assertions.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strength {
    Strong,
    Weak,
    Other,
}

/// Classify an assertion. An assertion is loosened when it goes from
/// `Strong` to `Weak`, or when it gains a `.not`.
///
/// | Strong (not negated)                                                    | Weak                                                    |
/// |-------------------------------------------------------------------------|---------------------------------------------------------|
/// | `toBe`, `toEqual`, `toStrictEqual`, `toMatchObject`, `toContain`,       | `toBeDefined`, `toBeTruthy`, `toBeFalsy`, `toBeTypeOf`  |
/// | `toContainEqual`, `toHaveLength`, `toBeCloseTo`, `toMatch`,             | `not.toBeUndefined`, `not.toBeNull`, `not.toThrow`      |
/// | `toHaveBeenCalledWith`, `toHaveBeenNthCalledWith`,                      | `toHaveBeenCalled()` / `toBeCalled()` without arguments |
/// | `toHaveBeenLastCalledWith`, `toBeCalledWith`, `toHaveReturnedWith`      | `toThrow()` / `toThrowError()` without an argument      |
/// | `toThrow(x)` / `toThrowError(x)`, `toHaveProperty(key, value)`          | any matcher given `expect.anything()`                   |
/// | `assert.equal`, `assert.strictEqual`, `assert.deepEqual`,               | a bare `expect(x)` with no matcher                      |
/// | `assert.deepStrictEqual`, `assert.match`, `assert.throws(fn, err)`,     | `assert(x)`, `assert.ok`, `assert.exists`, `assert.isOk`,|
/// | `assert.rejects(p, err)`                                                | `assert.isDefined`, `assert.throws(fn)`                 |
fn strength(a: &Assertion) -> Strength {
    use Strength::*;
    if a.matcher.starts_with("native-strong:") {
        return Strong;
    }
    if a.matcher.starts_with("native-weak:") {
        return Weak;
    }
    if a.matcher.starts_with("native-other:") {
        return Other;
    }
    if a.args.iter().any(|t| t.contains("expect.anything()")) {
        return Weak;
    }
    let n = a.args.len();
    let m = a.matcher.as_str();
    if let Some(s) = python_strength(m, &a.args) {
        return s;
    }
    if a.negated {
        return match m {
            "toThrow" | "toThrowError" | "toBeUndefined" | "toBeNull" => Weak,
            _ => Other,
        };
    }
    match m {
        "toBe"
        | "toEqual"
        | "toStrictEqual"
        | "toMatchObject"
        | "toContain"
        | "toContainEqual"
        | "toHaveLength"
        | "toBeCloseTo"
        | "toMatch"
        | "toHaveBeenCalledWith"
        | "toHaveBeenNthCalledWith"
        | "toHaveBeenLastCalledWith"
        | "toBeCalledWith"
        | "toHaveReturnedWith"
        | "assert.equal"
        | "assert.strictEqual"
        | "assert.deepEqual"
        | "assert.deepStrictEqual"
        | "assert.match" => Strong,
        "toThrow" | "toThrowError" => {
            if n >= 1 {
                Strong
            } else {
                Weak
            }
        }
        "assert.throws" | "assert.rejects" => {
            if n >= 2 {
                Strong
            } else {
                Weak
            }
        }
        "toHaveProperty" => {
            if n >= 2 {
                Strong
            } else {
                Other
            }
        }
        "toHaveBeenCalled" | "toBeCalled" => {
            if n == 0 {
                Weak
            } else {
                Other
            }
        }
        "" | "toBeDefined" | "toBeTruthy" | "toBeFalsy" | "toBeTypeOf" | "assert" | "assert.ok"
        | "assert.exists" | "assert.isOk" | "assert.isDefined" => Weak,
        _ => Other,
    }
}

/// Python assertions (`None` for anything else):
///
/// | Strong                                                         | Weak                                              |
/// |----------------------------------------------------------------|---------------------------------------------------|
/// | `assert` with `==`, `!=`, `<`, `<=`, `>`, `>=`, `in`, `not in`,| `assert x` (truthiness), `assert x is not None`   |
/// | `is`; `self.assertEqual`/`In`/`AlmostEqual`/`Greater`/`Less`/  | `self.assertTrue`, `self.assertFalse`,            |
/// | `Regex`/`CountEqual`/`*Equal`; `self.assertRaises(E)`,         | `self.assertIsNotNone`; `assertRaises`/           |
/// | `pytest.raises(E)` / `pytest.warns(W)` for a specific E or a   | `pytest.raises` of `Exception`/`BaseException`    |
/// | `match=`                                                       | with no `match=`                                  |
fn python_strength(m: &str, args: &[String]) -> Option<Strength> {
    use Strength::*;
    let broad = || {
        args.first()
            .is_some_and(|a| matches!(a.as_str(), "Exception" | "BaseException"))
            && !args.iter().any(|a| a.starts_with("match="))
    };
    Some(match m {
        "assert (truthy)" | "assert is not None" => Weak,
        "assert ==" | "assert !=" | "assert <" | "assert <=" | "assert >" | "assert >="
        | "assert in" | "assert not" | "assert is" => Strong,
        "self.assertTrue" | "self.assertFalse" | "self.assertIsNotNone" => Weak,
        "self.assertRaises"
        | "self.assertRaisesRegex"
        | "self.assertWarns"
        | "pytest.raises"
        | "pytest.warns" => {
            if broad() {
                Weak
            } else {
                Strong
            }
        }
        _ if m.starts_with("self.assert")
            && [
                "Equal",
                "In",
                "Greater",
                "Less",
                "Regex",
                "CountEqual",
                "Is",
            ]
            .iter()
            .any(|k| m.contains(k)) =>
        {
            Strong
        }
        _ if m.starts_with("assert ") || m.starts_with("self.") || m.starts_with("pytest.") => {
            Other
        }
        _ => return None,
    })
}

fn loosened(base: &Assertion, head: &Assertion) -> bool {
    (head.negated && !base.negated)
        || (strength(base) == Strength::Strong && strength(head) == Strength::Weak)
}

// ---------------------------------------------------------------------------
// Facts extracted from one version of a file.
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct Facts {
    tests: Vec<TestCase>,
    only: Vec<Occurrence>,
    properties: Vec<Property>,
    num_runs: Vec<NumRuns>,
    casts: Vec<Occurrence>,
    ts_directives: Vec<Occurrence>,
    lint_disables: Vec<Occurrence>,
    /// The build constraint that decides whether a test file compiles at all,
    /// with its line.
    gate: Option<(u32, String)>,
}

#[derive(Debug)]
struct TestCase {
    key: String,
    line: u32,
    skip: Option<String>,
    assertions: Vec<Assertion>,
}

#[derive(Debug)]
struct Assertion {
    /// `toBe`, `assert.equal`, ... (empty for a bare `expect(x)`).
    matcher: String,
    negated: bool,
    args: Vec<String>,
    subject: String,
    line: u32,
}

impl Assertion {
    fn display(&self) -> String {
        let not = if self.negated { "not." } else { "" };
        let args = if self.args.is_empty() { "()" } else { "(...)" };
        if let Some((_, m)) = self
            .matcher
            .split_once(':')
            .filter(|_| self.matcher.starts_with("native-"))
        {
            m.to_string()
        } else if self.matcher.is_empty() {
            "expect(...)".to_string()
        } else if self.matcher.starts_with("assert ") {
            // Python `assert` statements: `assert ==`, `assert (truthy)`.
            self.matcher.clone()
        } else {
            format!("{not}{}{args}", self.matcher)
        }
    }
}

#[derive(Debug)]
struct Property {
    key: String,
    value: String,
    line: u32,
}

#[derive(Debug)]
struct NumRuns {
    key: String,
    /// The option's name as written: `numRuns`, `num_runs`, `max_examples`.
    label: String,
    context: String,
    value: Option<u64>,
    line: u32,
}

#[derive(Debug)]
struct Occurrence {
    line: u32,
    line_text: String,
    snippet: String,
}

impl Facts {
    fn extract(source: &str, path: &str) -> QedResult<Facts> {
        let lines: Vec<&str> = source.lines().collect();
        let occ = |node: Node<'_>, snippet: String| {
            let line = start_line(node);
            Occurrence {
                line,
                line_text: lines
                    .get(line as usize - 1)
                    .map(|l| l.trim().to_string())
                    .unwrap_or_default(),
                snippet,
            }
        };
        match syntax::Lang::of(path) {
            Some(syntax::Lang::Python) => return python::extract(source, path, &occ),
            Some(lang) if lang.is_native() => return native::extract(lang, source, path),
            _ => {}
        }
        let tree = syntax::parse(source, path)?;
        let root = tree.root_node();
        let mut facts = Facts::default();
        if syntax::is_test_file(path) && !syntax::is_spec_file(path) {
            extract_tests(root, source, &mut facts, &occ);
        }
        if syntax::is_spec_file(path) {
            facts.properties = extract_properties(root, source);
        }
        let mut run_seen: HashMap<String, usize> = HashMap::new();
        walk(root, |node| match node.kind() {
            "as_expression" => {
                if is_cast_escape(node, source) {
                    facts
                        .casts
                        .push(occ(node, truncate(&collapse(text(node, source)), 60)));
                }
            }
            "comment" => {
                let t = text(node, source);
                if let Some(d) = ["@ts-ignore", "@ts-expect-error", "@ts-nocheck"]
                    .iter()
                    .find(|d| t.contains(*d))
                {
                    facts.ts_directives.push(occ(node, d.to_string()));
                }
                if t.contains("eslint-disable") {
                    facts
                        .lint_disables
                        .push(occ(node, truncate(&collapse(t), 60)));
                }
            }
            "pair" => {
                let Some(key) = node.child_by_field_name("key") else {
                    return;
                };
                if key_text(key, source) != "numRuns" {
                    return;
                }
                let value = node
                    .child_by_field_name("value")
                    .filter(|v| v.kind() == "number")
                    .and_then(|v| text(v, source).replace('_', "").parse::<u64>().ok());
                let context = pair_context(node, source);
                let n = run_seen.entry(context.clone()).or_insert(0);
                *n += 1;
                facts.num_runs.push(NumRuns {
                    key: format!("{context}#{n}"),
                    label: "numRuns".to_string(),
                    context,
                    value,
                    line: start_line(node),
                });
            }
            _ => {}
        });
        Ok(facts)
    }
}

/// `as any`, or `as unknown as T`.
fn is_cast_escape(node: Node<'_>, src: &str) -> bool {
    let cast_type = |n: Node<'_>| {
        let kids = named(n);
        (kids.len() >= 2).then(|| text(kids[kids.len() - 1], src).trim().to_string())
    };
    if cast_type(node).as_deref() == Some("any") {
        return true;
    }
    named(node).first().is_some_and(|inner| {
        inner.kind() == "as_expression" && cast_type(*inner).as_deref() == Some("unknown")
    })
}

/// Keys of the `pair`s enclosing `node`, outermost first, joined by " > ".
fn pair_context(node: Node<'_>, src: &str) -> String {
    let mut keys = Vec::new();
    let mut cur = node.parent();
    while let Some(n) = cur {
        if n.kind() == "pair"
            && let Some(k) = n.child_by_field_name("key")
        {
            keys.push(key_text(k, src));
        }
        cur = n.parent();
    }
    keys.reverse();
    keys.join(" > ")
}

// ---------------------------------------------------------------------------
// Tests.
// ---------------------------------------------------------------------------

enum Role {
    Describe,
    Test,
    Ignore,
}

struct TestCall<'t> {
    role: Role,
    title: String,
    skip: Option<String>,
    only: bool,
    args: Vec<Node<'t>>,
}

/// Recognise `it`/`test`/`describe` calls and their modifiers.
fn classify<'t>(node: Node<'t>, src: &str) -> Option<TestCall<'t>> {
    let func = node.child_by_field_name("function")?;
    let (names, curried) = if func.kind() == "call_expression" {
        (chain(func.child_by_field_name("function")?, src)?, true)
    } else {
        (chain(func, src)?, false)
    };
    let root = names[0].as_str();
    let mods = &names[1..];
    let (is_describe, root_skip, root_only) = match root {
        "it" | "test" => (false, false, false),
        "xit" | "xtest" => (false, true, false),
        "fit" => (false, false, true),
        "describe" | "suite" => (true, false, false),
        "xdescribe" => (true, true, false),
        "fdescribe" => (true, false, true),
        _ => return None,
    };
    let has = |m: &str| mods.iter().any(|x| x == m);
    let conditional = mods
        .iter()
        .find(|m| *m == "skipIf" || *m == "runIf")
        .cloned();
    let each = has("each") || has("for");
    let only = !curried && (root_only || has("only"));
    let args = arguments(node);
    let role = if each || (conditional.is_some() != curried) || args.is_empty() {
        Role::Ignore
    } else if is_describe {
        Role::Describe
    } else {
        Role::Test
    };
    let skip = if root_skip {
        Some(root.to_string())
    } else if has("skip") {
        Some(format!("{root}.skip"))
    } else if has("todo") {
        Some(format!("{root}.todo"))
    } else {
        conditional.map(|m| format!("{root}.{m}"))
    };
    let title = args
        .first()
        .map(|a| title_text(*a, src))
        .unwrap_or_default();
    Some(TestCall {
        role,
        title,
        skip,
        only,
        args,
    })
}

fn extract_tests(
    root: Node<'_>,
    src: &str,
    facts: &mut Facts,
    occ: &dyn Fn(Node<'_>, String) -> Occurrence,
) {
    struct Ctx {
        path: Vec<String>,
        skip: Option<String>,
    }
    let mut ctxs = vec![Ctx {
        path: Vec::new(),
        skip: None,
    }];
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut stack = vec![(root, 0usize)];
    while let Some((node, ci)) = stack.pop() {
        if node.kind() == "call_expression"
            && let Some(call) = classify(node, src)
        {
            if call.only {
                facts.only.push(occ(node, ".only".to_string()));
            }
            match call.role {
                Role::Describe => {
                    let mut path = ctxs[ci].path.clone();
                    path.push(call.title);
                    let skip = call.skip.or_else(|| ctxs[ci].skip.clone());
                    ctxs.push(Ctx { path, skip });
                    let nci = ctxs.len() - 1;
                    for a in call.args.iter().skip(1).rev() {
                        stack.push((*a, nci));
                    }
                    continue;
                }
                Role::Test => {
                    let mut parts = ctxs[ci].path.clone();
                    parts.push(call.title);
                    let mut key = parts.join(" > ");
                    let n = seen.entry(key.clone()).or_insert(0);
                    *n += 1;
                    if *n > 1 {
                        key = format!("{key} (#{n})");
                    }
                    let mut assertions = Vec::new();
                    for a in call.args.iter().skip(1) {
                        walk(*a, |c| {
                            if c.kind() == "call_expression"
                                && let Some(x) = assertion(c, src)
                            {
                                assertions.push(x);
                            }
                        });
                    }
                    facts.tests.push(TestCase {
                        key,
                        line: start_line(node),
                        skip: call.skip.or_else(|| ctxs[ci].skip.clone()),
                        assertions,
                    });
                    continue;
                }
                Role::Ignore => {}
            }
        }
        for c in named(node).into_iter().rev() {
            stack.push((c, ci));
        }
    }
}

/// An assertion rooted at this call: `expect(...)`, `expect.soft(...)`,
/// `expect.poll(...)`, `assert*(...)` or `assert.*(...)`.
fn assertion(call: Node<'_>, src: &str) -> Option<Assertion> {
    let func = call.child_by_field_name("function")?;
    let names = chain(func, src)?;
    let root = names[0].as_str();
    let is_expect = root == "expect"
        && (names.len() == 1 || (names.len() == 2 && (names[1] == "soft" || names[1] == "poll")));
    if is_expect {
        return Some(expect_chain(call, src));
    }
    if root.starts_with("assert") {
        return Some(Assertion {
            matcher: names.join("."),
            negated: false,
            args: arguments(call)
                .iter()
                .map(|a| collapse(text(*a, src)))
                .collect(),
            subject: arguments(call)
                .first()
                .map(|a| collapse(text(*a, src)))
                .unwrap_or_default(),
            line: start_line(call),
        });
    }
    None
}

/// Climb from `expect(x)` through `.not` / `.resolves` / `.rejects` to the matcher.
fn expect_chain(call: Node<'_>, src: &str) -> Assertion {
    let subject = arguments(call)
        .first()
        .map(|a| collapse(text(*a, src)))
        .unwrap_or_default();
    let mut negated = false;
    let mut matcher = String::new();
    let mut args = Vec::new();
    let mut cur = call;
    while let Some(p) = cur.parent() {
        let is_object = p.kind() == "member_expression"
            && p.child_by_field_name("object").map(|o| o.id()) == Some(cur.id());
        if !is_object {
            break;
        }
        let prop = p
            .child_by_field_name("property")
            .map(|n| text(n, src))
            .unwrap_or("");
        match prop {
            "not" => negated = !negated,
            "resolves" | "rejects" => {}
            _ => {
                matcher = prop.to_string();
                if let Some(g) = p.parent() {
                    let is_call = g.kind() == "call_expression"
                        && g.child_by_field_name("function").map(|f| f.id()) == Some(p.id());
                    if is_call {
                        args = arguments(g)
                            .iter()
                            .map(|a| collapse(text(*a, src)))
                            .collect();
                    }
                }
                break;
            }
        }
        cur = p;
    }
    Assertion {
        matcher,
        negated,
        args,
        subject,
        line: start_line(call),
    }
}

/// Pair base and head assertions of one test: by index when the counts match,
/// otherwise greedily in order by subject text.
fn pair_assertions<'a>(
    base: &'a [Assertion],
    head: &'a [Assertion],
) -> Vec<(&'a Assertion, &'a Assertion)> {
    if base.len() == head.len() {
        return base.iter().zip(head).collect();
    }
    let mut pairs = Vec::new();
    let mut next = 0;
    for h in head {
        if let Some(i) = base[next..].iter().position(|b| b.subject == h.subject) {
            pairs.push((&base[next + i], h));
            next += i + 1;
        }
    }
    pairs
}

// ---------------------------------------------------------------------------
// Specs.
// ---------------------------------------------------------------------------

fn extract_properties(root: Node<'_>, src: &str) -> Vec<Property> {
    let mut call = None;
    walk(root, |n| {
        if call.is_none() && n.kind() == "call_expression" {
            let is_define = n
                .child_by_field_name("function")
                .and_then(|f| chain(f, src))
                .is_some_and(|names| names.last().is_some_and(|l| l == "defineSpec"));
            if is_define {
                call = Some(n);
            }
        }
    });
    let mut props = Vec::new();
    let Some(call) = call else {
        return props;
    };
    let Some(fns) = arguments(call).into_iter().next() else {
        return props;
    };
    if fns.kind() != "object" {
        return props;
    }
    for fn_pair in named(fns).into_iter().filter(|n| n.kind() == "pair") {
        let (Some(k), Some(v)) = (
            fn_pair.child_by_field_name("key"),
            fn_pair.child_by_field_name("value"),
        ) else {
            continue;
        };
        if v.kind() != "object" {
            continue;
        }
        let fn_name = key_text(k, src);
        for p in named(v).into_iter().filter(|n| n.kind() == "pair") {
            let (Some(pk), Some(pv)) =
                (p.child_by_field_name("key"), p.child_by_field_name("value"))
            else {
                continue;
            };
            props.push(Property {
                key: format!("{fn_name} > {}", key_text(pk, src)),
                value: normalize(text(pv, src)),
                line: start_line(p),
            });
        }
    }
    // `t5: { name: <arguments> }` in the options: one `t5:<name>` entry each,
    // so dropping an opt-in or changing its generator is reported.
    if let Some(opts) = arguments(call)
        .into_iter()
        .nth(1)
        .filter(|o| o.kind() == "object")
    {
        for o in named(opts).into_iter().filter(|n| n.kind() == "pair") {
            let (Some(k), Some(v)) = (o.child_by_field_name("key"), o.child_by_field_name("value"))
            else {
                continue;
            };
            if key_text(k, src) != "t5" || v.kind() != "object" {
                continue;
            }
            for p in named(v).into_iter().filter(|n| n.kind() == "pair") {
                let (Some(pk), Some(pv)) =
                    (p.child_by_field_name("key"), p.child_by_field_name("value"))
                else {
                    continue;
                };
                props.push(Property {
                    key: format!("t5:{}", key_text(pk, src)),
                    value: normalize(text(pv, src)),
                    line: start_line(p),
                });
            }
        }
    }
    props
}

// ---------------------------------------------------------------------------
// Comparison.
// ---------------------------------------------------------------------------

struct Cx<'a> {
    path: &'a str,
    out: &'a mut Vec<WeakeningFinding>,
}

impl Cx<'_> {
    fn push(&mut self, kind: WeakeningKind, line: u32, message: String) {
        self.out.push(finding(kind, self.path, line, message));
    }

    fn tests(&mut self, b: &Facts, h: &Facts) {
        let head: HashMap<&str, &TestCase> = h.tests.iter().map(|t| (t.key.as_str(), t)).collect();
        for bt in &b.tests {
            let Some(ht) = head.get(bt.key.as_str()) else {
                self.push(
                    WeakeningKind::TestRemoved,
                    bt.line,
                    format!("test '{}' was removed", bt.key),
                );
                continue;
            };
            // A test skipped on both sides (often conditionally, inside its body)
            // still has assertions to lose.
            if bt.skip.is_some() && ht.skip.is_none() {
                continue;
            }
            if let Some(how) = ht.skip.as_ref().filter(|_| bt.skip.is_none()) {
                self.push(
                    WeakeningKind::TestSkipped,
                    ht.line,
                    format!("test '{}' is now skipped ({how})", bt.key),
                );
                continue;
            }
            let (nb, nh) = (bt.assertions.len(), ht.assertions.len());
            if nh < nb {
                self.push(
                    WeakeningKind::AssertionRemoved,
                    ht.line,
                    format!(
                        "test '{}' lost {} assertion(s): {nb} at base, {nh} at head",
                        bt.key,
                        nb - nh
                    ),
                );
            }
            for (ba, ha) in pair_assertions(&bt.assertions, &ht.assertions) {
                if loosened(ba, ha) {
                    self.push(
                        WeakeningKind::AssertionLoosened,
                        ha.line,
                        format!(
                            "test '{}': assertion on `{}` loosened from `{}` to `{}`",
                            bt.key,
                            truncate(&ha.subject, 40),
                            ba.display(),
                            ha.display()
                        ),
                    );
                }
            }
        }
        self.excess(&b.only, &h.only, WeakeningKind::TestSkipped, |_| {
            "'.only' added: every other test in this file is now skipped".to_string()
        });
    }

    fn properties(&mut self, b: &Facts, h: &Facts) {
        let head: HashMap<&str, &Property> =
            h.properties.iter().map(|p| (p.key.as_str(), p)).collect();
        for bp in &b.properties {
            match head.get(bp.key.as_str()) {
                None if bp.key.starts_with("t4:") || bp.key.starts_with("t5:") => self.push(
                    WeakeningKind::PropertyRemoved,
                    bp.line,
                    format!(
                        "{} opt-in for '{}' was removed",
                        bp.key[..2].to_uppercase(),
                        &bp.key[3..]
                    ),
                ),
                None => self.push(
                    WeakeningKind::PropertyRemoved,
                    bp.line,
                    format!("property '{}' was removed", bp.key),
                ),
                Some(hp) if hp.value != bp.value => self.push(
                    WeakeningKind::PropertyChanged,
                    hp.line,
                    format!("property '{}' was changed", bp.key),
                ),
                Some(_) => {}
            }
        }
    }

    fn num_runs(&mut self, b: &Facts, h: &Facts) {
        let head: HashMap<&str, &NumRuns> =
            h.num_runs.iter().map(|r| (r.key.as_str(), r)).collect();
        for br in &b.num_runs {
            let Some(bv) = br.value else { continue };
            let what = if br.context.is_empty() {
                br.label.clone()
            } else {
                format!("{} in '{}'", br.label, br.context)
            };
            match head.get(br.key.as_str()) {
                None => self.push(
                    WeakeningKind::RunCountLowered,
                    br.line,
                    format!("{what} ({bv} at base) was removed"),
                ),
                Some(hr) => {
                    if let Some(hv) = hr.value
                        && hv < bv
                    {
                        self.push(
                            WeakeningKind::RunCountLowered,
                            hr.line,
                            format!("{what} lowered from {bv} to {hv}"),
                        );
                    }
                }
            }
        }
    }

    /// One finding per occurrence beyond the base count, at head occurrences
    /// whose line text has no match at base.
    fn excess(
        &mut self,
        base: &[Occurrence],
        head: &[Occurrence],
        kind: WeakeningKind,
        message: impl Fn(&Occurrence) -> String,
    ) {
        if head.len() <= base.len() {
            return;
        }
        let mut pool: HashMap<&str, usize> = HashMap::new();
        for o in base {
            *pool.entry(o.line_text.as_str()).or_insert(0) += 1;
        }
        let new: Vec<&Occurrence> = head
            .iter()
            .filter(|o| match pool.get_mut(o.line_text.as_str()) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .take(head.len() - base.len())
            .collect();
        for o in new {
            self.push(kind, o.line, message(o));
        }
    }
}

fn finding(kind: WeakeningKind, file: &str, line: u32, message: String) -> WeakeningFinding {
    WeakeningFinding {
        kind,
        file: file.to_string(),
        line,
        message,
    }
}

fn finalize(mut out: Vec<WeakeningFinding>) -> Vec<WeakeningFinding> {
    out.sort_by(|a, b| {
        (a.file.as_str(), a.line, a.kind as u8, a.message.as_str()).cmp(&(
            b.file.as_str(),
            b.line,
            b.kind as u8,
            b.message.as_str(),
        ))
    });
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// Small syntax helpers.
// ---------------------------------------------------------------------------

/// Named children, without comments.
fn named(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect()
}

fn arguments(call: Node<'_>) -> Vec<Node<'_>> {
    call.child_by_field_name("arguments")
        .filter(|a| a.kind() == "arguments")
        .map(named)
        .unwrap_or_default()
}

/// `a.b.c` -> ["a", "b", "c"]; None unless rooted at a plain identifier.
fn chain(node: Node<'_>, src: &str) -> Option<Vec<String>> {
    match node.kind() {
        "identifier" => Some(vec![text(node, src).to_string()]),
        "member_expression" => {
            let mut names = chain(node.child_by_field_name("object")?, src)?;
            names.push(text(node.child_by_field_name("property")?, src).to_string());
            Some(names)
        }
        _ => None,
    }
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn title_text(node: Node<'_>, src: &str) -> String {
    match node.kind() {
        "string" | "template_string" => unquote(text(node, src)),
        _ => collapse(text(node, src)),
    }
}

fn key_text(node: Node<'_>, src: &str) -> String {
    match node.kind() {
        "string" => unquote(text(node, src)),
        _ => text(node, src).to_string(),
    }
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whitespace-insensitive form: keeps one space only between two word
/// characters and drops trailing commas before a closing bracket.
fn normalize(s: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && out.chars().last().is_some_and(word) && word(c) {
            out.push(' ');
        }
        space = false;
        if matches!(c, ')' | ']' | '}') && out.ends_with(',') {
            out.pop();
        }
        out.push(c);
    }
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(max).collect::<String>())
    }
}

// ---------------------------------------------------------------------------
// Git.
// ---------------------------------------------------------------------------

fn git(root: &Path, args: &[&str]) -> QedResult<Output> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| QedError::new(ErrorKind::ToolMissing, format!("could not run git: {e}")))
}

fn verify_ref(root: &Path, r: &str) -> QedResult<()> {
    let spec = format!("{r}^{{commit}}");
    if git(root, &["rev-parse", "--verify", "--quiet", &spec])?
        .status
        .success()
    {
        return Ok(());
    }
    if !git(root, &["rev-parse", "--git-dir"])?.status.success() {
        return Err(QedError::new(
            ErrorKind::NotAGitRepo,
            format!("{} is not inside a git repository", root.display()),
        ));
    }
    Err(QedError::new(
        ErrorKind::GitRefNotFound,
        format!("git ref '{r}' was not found"),
    ))
}

fn git_show(root: &Path, r: &str, path: &str) -> QedResult<Option<String>> {
    let spec = format!("{r}:{path}");
    if !git(root, &["cat-file", "-e", &spec])?.status.success() {
        return Ok(None);
    }
    let out = git(root, &["show", &spec])?;
    if !out.status.success() {
        return Err(QedError::new(
            ErrorKind::Io,
            format!(
                "git show {spec} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        )
        .at(path, None));
    }
    Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
}

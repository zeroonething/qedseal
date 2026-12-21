//! Adapters built into the `qedseal` binary for Go, Rust, Java, Kotlin, C#,
//! PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir.
//!
//! Each runs as `qedseal adapter <language>` and speaks adapter protocol v0
//! (docs/adapter-protocol.md) like the TypeScript and Python adapters, so the
//! core treats it as any other adapter process. What differs per language is
//! a [`Toolchain`]: how to detect a project, what T0 and T1 run, and how to run
//! the approved properties. Mutation testing ([`mutate`]) and the protocol
//! loop ([`server`]) are shared, so verdicts mean the same thing everywhere.

pub mod inputs;
pub mod mutate;
pub mod runner;
pub mod server;
pub mod workspace;

mod clang;
mod dart;
mod dotnet;
mod elixir;
pub use dotnet::ensure_spec_exclusion;
mod go;
mod jvm;
mod php;
mod ruby;
mod rust_lang;
mod scala;
mod swift;

use crate::core::exec::{ExecResult, run_process, tail, tool_verdict};
use crate::core::syntax::Lang;
use crate::core::types::{
    Details, FunctionRef, RunCommand, RunSettings, StepResult, Tier, ToolVersion, Verdict,
};
use crate::spec::native::NativeSpec;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What one request runs against.
pub struct Cx {
    pub root: PathBuf,
    pub config: Value,
    pub settings: RunSettings,
}

impl Cx {
    /// A string setting from `adapterConfig`.
    pub fn cfg_str(&self, key: &str) -> Option<String> {
        self.config.get(key)?.as_str().map(String::from)
    }

    /// A command (`["mvn", "-q", "test"]`) from `adapterConfig`.
    pub fn cfg_argv(&self, key: &str) -> Option<Vec<String>> {
        let arr = self.config.get(key)?.as_array()?;
        let argv: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        (!argv.is_empty() && argv.len() == arr.len()).then_some(argv)
    }

    pub fn cfg_u64(&self, key: &str) -> Option<u64> {
        self.config.get(key)?.as_u64()
    }

    pub fn has(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.settings.step_timeout_ms)
    }
}

/// How a properties run proves that it checked what it was asked to. An exit
/// code of 0 is not enough: a filter that matches no test, or shipped code
/// that calls `exit(0)`, also ends with 0.
#[derive(Debug, Clone, Default)]
pub enum Ran {
    /// Nothing beyond the exit code (the project's own tests, tools).
    #[default]
    Exit,
    /// The harness prints this line, unique to the run, after its last check.
    Marker(String),
    /// The runner reports how many tests ran; at least this many must have.
    Count(fn(&str) -> usize, usize),
    /// The runner reports the tests that passed by name; every test of every
    /// group (one group per approved property) must be among them.
    Names(fn(&Path, &str) -> Vec<String>, Vec<Vec<String>>),
}

/// A command to run in a workspace, with the environment it needs.
#[derive(Debug, Clone)]
pub struct Run {
    pub argv: Vec<String>,
    /// Working directory, relative to the workspace root.
    pub cwd: String,
    pub env: Vec<(String, String)>,
    pub ran: Ran,
}

impl Run {
    pub fn new(argv: &[&str]) -> Run {
        Run {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            cwd: ".".into(),
            env: Vec::new(),
            ran: Ran::Exit,
        }
    }

    /// Why a run that exited 0 in `ws` did not check everything, if so.
    pub fn incomplete(&self, ws: &Path, r: &ExecResult) -> Option<String> {
        let out = format!("{}\n{}", r.stdout, r.stderr);
        match &self.ran {
            Ran::Exit => None,
            Ran::Marker(m) => (!out.lines().any(|l| l.trim_end().ends_with(m.as_str()))).then(|| {
                "ended before every input was checked (the code under test may have exited the process)"
                    .to_string()
            }),
            Ran::Count(count, want) => {
                let n = count(&out);
                (n < *want).then(|| format!("ran {n} of {want} property tests"))
            }
            Ran::Names(names, groups) => {
                let passed = names(ws, &out);
                let missing: Vec<String> = groups
                    .iter()
                    .flatten()
                    .filter(|n| !passed.contains(n))
                    .cloned()
                    .collect();
                (!missing.is_empty())
                    .then(|| format!("did not run {}", missing.join(", ")))
            }
        }
    }

    pub fn argv(argv: Vec<String>) -> Run {
        Run {
            argv,
            cwd: ".".into(),
            env: Vec::new(),
            ran: Ran::Exit,
        }
    }

    pub fn exec(&self, root: &Path, timeout: Duration) -> ExecResult {
        let cwd = root.join(&self.cwd);
        // A relative program path (`vendor/bin/phpunit`, `./gradlew`) means
        // the one in the working directory, not in QEDseal's own.
        let mut argv = self.argv.clone();
        if let Some(p) = argv.first_mut()
            && p.contains('/')
            && Path::new(p.as_str()).is_relative()
        {
            *p = cwd.join(p.as_str()).display().to_string();
        }
        run_process(&argv, &cwd, timeout, &self.env, None)
    }
}

/// The model a T5 differential test compares against.
pub struct Model {
    /// The repo-relative `.qed.dfy` file.
    pub file: String,
    /// The Dafny function's name.
    pub name: String,
    /// Where `dafny translate` wrote the translation.
    pub path: PathBuf,
}

/// One language's tools.
pub trait Toolchain: Sync {
    fn lang(&self) -> Lang;

    /// Can this toolchain handle the repository? (supported, reasons, suggested adapterConfig)
    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value);

    /// Commands whose `--version` output names a tool a verdict depends on.
    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)>;

    /// T0: compiler and configured linters.
    fn t0(&self, cx: &Cx) -> Vec<StepResult>;

    /// The project's test command (T1, and the mutation kill check).
    fn test_command(&self, cx: &Cx) -> Run;

    /// The test command in a workspace copy (a long-lived build server there).
    fn test_command_ws(&self, cx: &Cx) -> Run {
        self.test_command(cx)
    }

    /// Clean up after work in a workspace copy (stop a build server).
    fn ws_finish(&self, _ws: &Path) {}

    /// Environment for runs in a workspace copy (shared build caches).
    fn ws_env(&self, _cx: &Cx) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Whether the project's test command also runs the spec's properties
    /// (the spec is a test class the runner finds), so mutation testing runs
    /// it alone instead of both.
    fn tests_cover_spec(&self) -> bool {
        false
    }

    /// Whether the build tool may compare timestamps by the second (Make does
    /// on macOS). Two mutants within one second would then share a build, so
    /// mutation testing waits for the clock between them.
    fn coarse_timestamps(&self) -> bool {
        false
    }

    /// A quick build that tells a mutant that does not compile (unviable)
    /// from one the tests kill. `None` when the test command already says so.
    fn build_command(&self, _cx: &Cx) -> Option<Run> {
        None
    }

    /// Output of a failed build or test run that means the code did not
    /// compile, so the mutant is unviable rather than killed.
    fn compile_error(&self, _output: &str) -> bool {
        false
    }

    /// Prepare `ws` (a copy of the repository) so the approved properties of
    /// `function` run, and say how to run them. `Err` is a could-not-tell reason.
    fn properties(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String>;

    /// The T4 check, for languages that have one.
    fn t4(
        &self,
        _cx: &Cx,
        _ws: &Path,
        _spec_file: &str,
        _spec: &NativeSpec,
        _function: &FunctionRef,
    ) -> Option<Vec<StepResult>> {
        None
    }

    /// The T3 differential test against a translated Dafny model.
    fn differential(
        &self,
        _cx: &Cx,
        _ws: &Path,
        _function: &FunctionRef,
        _t5: &crate::spec::native::T5,
        _model: &Model,
    ) -> Option<Result<inputs::HarnessRun, String>> {
        None
    }

    /// How to install what is missing, for could-not-tell summaries.
    fn install_hint(&self) -> &'static str;
}

/// The toolchain for a built-in adapter id.
pub fn toolchain(lang: Lang) -> Option<&'static dyn Toolchain> {
    Some(match lang {
        Lang::Go => &go::Go,
        Lang::Rust => &rust_lang::Rust,
        Lang::Java => &jvm::JAVA,
        Lang::Kotlin => &jvm::KOTLIN,
        Lang::CSharp => &dotnet::DotNet,
        Lang::Php => &php::Php,
        Lang::Ruby => &ruby::Ruby,
        Lang::C => &clang::C,
        Lang::Cpp => &clang::CPP,
        Lang::Scala => &scala::Scala,
        Lang::Swift => &swift::Swift,
        Lang::Dart => &dart::Dart,
        Lang::Elixir => &elixir::Elixir,
        Lang::TypeScript | Lang::Python => return None,
    })
}

/// Output that means a dependency or tool is missing or could not be fetched,
/// so the run says nothing about the code: could-not-tell, never a refusal.
fn missing_patterns(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Go => &[
            "no required module provides package",
            "missing go.sum entry",
            "cannot find module providing package",
            "proxy.golang.org",
        ],
        Lang::Rust => &[
            "no matching package named",
            "failed to download",
            "failed to get `",
            "crate or module `proptest`",
            "unresolved import `proptest`",
            "can't find crate for `proptest`",
            "no such command: `clippy`",
            "no such command: `kani`",
            "is not installed for the toolchain",
        ],
        Lang::Java | Lang::Kotlin => &[
            "Could not resolve",
            "Could not transfer artifact",
            "package net.jqwik.api does not exist",
            "nresolved reference 'jqwik'",
            "nresolved reference: jqwik",
            "Unable to locate a Java Runtime",
            "JAVA_HOME is not",
        ],
        Lang::Scala => &[
            "ResolveException",
            "error downloading",
            "scalacheck is not a member of",
            "Unable to locate a Java Runtime",
        ],
        Lang::CSharp => &[
            "error NU1",
            "namespace name 'FsCheck' could not be found",
            "A compatible .NET SDK was not found",
        ],
        Lang::Php => &["vendor/autoload.php", "Could not open input file: vendor/"],
        Lang::Ruby => &[
            "Bundler::GemNotFound",
            "Could not find gem",
            "cannot load such file -- minitest",
            "cannot load such file -- rspec",
            "cannot load such file -- bundler",
            "/exe/bundle (LoadError)",
        ],
        Lang::Swift => &[
            "unable to resolve module dependency: 'XCTest'",
            "unable to resolve module dependency: 'Testing'",
            "no such module 'XCTest'",
            "no such module 'Testing'",
            "plugin for module 'TestingMacros' not found",
            "failed to clone repository",
        ],
        Lang::Dart => &[
            "Could not find package",
            "No pubspec.lock file found",
            "Target of URI doesn't exist: 'package:test/",
            "Couldn't resolve the package 'test'",
        ],
        Lang::Elixir => &[
            "Unchecked dependencies for environment",
            "Can't continue due to errors on dependencies",
            "Could not find Hex",
        ],
        Lang::C | Lang::Cpp | Lang::TypeScript | Lang::Python => &[],
    }
}

/// The verdict of a tool's run: like [`tool_verdict`], except that a missing
/// tool inside a shell command (exit 126 or 127) and a missing dependency are
/// could-not-tell.
pub fn run_verdict(lang: Lang, r: &ExecResult) -> Verdict {
    let v = tool_verdict(r);
    if v != Verdict::Refused {
        return v;
    }
    if matches!(r.exit_code, Some(126 | 127)) {
        return Verdict::CouldNotTell;
    }
    let missing = missing_patterns(lang)
        .iter()
        .any(|p| r.stdout.contains(p) || r.stderr.contains(p));
    if missing { Verdict::CouldNotTell } else { v }
}

/// Why a run that could not tell did not finish.
pub fn unfinished(tc: &dyn Toolchain, r: &ExecResult, timeout_ms: u64) -> String {
    if r.timed_out {
        return format!("did not finish within {}s", timeout_ms / 1000);
    }
    let why = match (&r.spawn_error, r.exit_code) {
        (Some(e), _) => e.clone(),
        (None, None) => "killed by a signal".into(),
        (None, Some(_)) => format!("a tool or dependency is missing:\n{}\n", output_tail(r, 6)),
    };
    format!("could not run: {why}. {}", tc.install_hint())
}

pub fn step(tier: Tier, id: &str, verdict: Verdict, summary: impl Into<String>) -> StepResult {
    StepResult {
        tier,
        step: id.into(),
        verdict,
        summary: summary.into(),
        details: Details::default(),
        command: None,
        duration_ms: None,
    }
}

/// The last lines of a run's output, for a summary.
pub fn output_tail(r: &ExecResult, n: usize) -> String {
    let both = format!("{}\n{}", r.stdout, r.stderr);
    tail(both.trim(), n)
}

/// Run a tool in the repository and turn its exit into a step: 0 accepted,
/// another exit refused, a timeout or a missing tool could-not-tell.
pub fn tool_step(cx: &Cx, tc: &dyn Toolchain, tier: Tier, id: &str, run: &Run) -> StepResult {
    let r = run.exec(&cx.root, cx.timeout());
    let verdict = run_verdict(tc.lang(), &r);
    let what = run.argv.join(" ");
    let summary = match verdict {
        Verdict::Accepted => format!("`{what}` passed"),
        Verdict::Refused => format!(
            "`{what}` failed (exit {})\n{}",
            r.exit_code.unwrap_or(-1),
            output_tail(&r, 15)
        ),
        _ => format!(
            "`{what}` {}",
            unfinished(tc, &r, cx.settings.step_timeout_ms)
        ),
    };
    let mut s = step(tier, id, verdict, summary);
    s.command = Some(RunCommand {
        argv: run.argv.clone(),
        cwd: run.cwd.clone(),
        timeout_ms: cx.settings.step_timeout_ms,
    });
    s.duration_ms = Some(r.duration_ms);
    s
}

/// The first line of `<tool> --version`, or None when the tool is missing.
pub fn version_of(cx: &Cx, argv: &[String]) -> Option<String> {
    let r = run_process(argv, &cx.root, Duration::from_secs(60), &[], None);
    if r.exit_code != Some(0) {
        return None;
    }
    let out = if r.stdout.trim().is_empty() {
        &r.stderr
    } else {
        &r.stdout
    };
    out.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(120).collect())
}

pub fn tool_versions(tc: &dyn Toolchain, cx: &Cx) -> Vec<ToolVersion> {
    let mut out = vec![ToolVersion {
        name: format!("qedseal-{}", tc.lang().id()),
        version: crate::VERSION.to_string(),
    }];
    for (name, argv) in tc.version_commands(cx) {
        if let Some(v) = version_of(cx, &argv) {
            out.push(ToolVersion {
                name: name.to_string(),
                version: v,
            });
        }
    }
    out
}

/// `argv` as owned strings.
pub fn sv(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|s| s.to_string()).collect()
}

/// The short name of a function: `clamp` for `Cart.clamp`.
pub fn short_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The environment every property run gets: QEDseal's own seed and run
/// count, which spec templates read where a library has no variable of its own.
pub fn seed_env(seed: u64, runs: u32) -> Vec<(String, String)> {
    vec![
        ("QEDSEAL_SEED".into(), seed.to_string()),
        ("QEDSEAL_NUM_RUNS".into(), runs.to_string()),
    ]
}

/// The run count for a spec: its own `runs=`, else the config's.
pub fn runs_for(cx: &Cx, spec: &NativeSpec) -> u32 {
    spec.runs.unwrap_or(cx.settings.num_runs).max(1)
}

/// Inputs for a T5 differential test: the config's run count.
pub fn runs_for_t5(cx: &Cx) -> u32 {
    cx.settings.num_runs.max(1)
}

/// Functions a spec defines inside each block, by scoping name
/// (`PricingQed.WithinRange`), with their source text.
pub fn block_functions(
    spec_src: &str,
    spec_file: &str,
    blocks: &[&crate::spec::native::Block],
) -> Vec<Vec<crate::scope::FoundFunction>> {
    let found = crate::scope::functions_in(spec_src, spec_file).unwrap_or_default();
    blocks
        .iter()
        .map(|b| {
            found
                .iter()
                .filter(|f| f.start_line > b.line && f.start_line <= b.end_line)
                .cloned()
                .collect()
        })
        .collect()
}

/// Run a checker that takes one file at a time over every file, as one step.
pub fn each_file_step(
    cx: &Cx,
    tc: &dyn Toolchain,
    id: &str,
    argv: &[&str],
    files: &[String],
) -> StepResult {
    let what = argv.join(" ");
    if files.is_empty() {
        return step(
            Tier::T0,
            id,
            Verdict::Skipped,
            format!("no files for `{what}`"),
        );
    }
    let started = std::time::Instant::now();
    let mut verdict = Verdict::Accepted;
    let mut summary = format!("`{what}` passed on {} files", files.len());
    for f in files {
        let left = cx.timeout().saturating_sub(started.elapsed());
        if left.is_zero() {
            verdict = Verdict::CouldNotTell;
            summary = format!("`{what}` did not reach every file in time");
            break;
        }
        let mut run = Run::new(argv);
        run.argv.push(f.clone());
        let r = run.exec(&cx.root, left);
        match run_verdict(tc.lang(), &r) {
            Verdict::Accepted => continue,
            Verdict::Refused => {
                verdict = Verdict::Refused;
                summary = format!("`{what} {f}` failed:\n{}", output_tail(&r, 6));
            }
            v => {
                verdict = v;
                summary = format!(
                    "`{what} {f}` {}",
                    unfinished(tc, &r, cx.settings.step_timeout_ms)
                );
            }
        }
        break;
    }
    let mut s = step(Tier::T0, id, verdict, summary);
    s.duration_ms = Some(started.elapsed().as_millis() as u64);
    s.command = Some(RunCommand {
        argv: argv
            .iter()
            .map(|a| a.to_string())
            .chain(["<each file>".into()])
            .collect(),
        cwd: ".".into(),
        timeout_ms: cx.settings.step_timeout_ms,
    });
    s
}

/// Source text shortened for a one-line description.
pub fn short_text(t: &str) -> String {
    let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 40 {
        format!("{}...", one.chars().take(37).collect::<String>())
    } else {
        one
    }
}

/// Parameter types of a function, by its scoping name (`Pricing.clamp`), read
/// from its parameter list: `x: Int` (Kotlin, Scala, Swift) or `int x` (Java,
/// C#, C). Annotations and modifiers are dropped.
pub fn param_types(lang: Lang, source: &str, path: &str, name: &str) -> Option<Vec<String>> {
    use crate::core::syntax;
    let f = crate::scope::functions_in(source, path)
        .ok()?
        .into_iter()
        .find(|f| f.name == name)?;
    let tree = syntax::parse(source, path).ok()?;
    let mut list = None;
    syntax::walk(tree.root_node(), |n| {
        if list.is_some() {
            return;
        }
        let line = n.start_position().row as u32 + 1;
        if line < f.start_line || line > f.end_line {
            return;
        }
        if matches!(
            n.kind(),
            "formal_parameters" | "function_value_parameters" | "parameter_list" | "parameters"
        ) {
            list = Some(n);
        }
    });
    let list = list?;
    let annotation = regex::Regex::new(r"@[\w.]+(\([^)]*\))?\s*").ok()?;
    let mut out = Vec::new();
    let mut cursor = list.walk();
    for p in list.named_children(&mut cursor) {
        let k = p.kind();
        if !k.contains("parameter") || k.contains("type_parameter") {
            continue;
        }
        let t = annotation
            .replace_all(syntax::text(p, source), "")
            .to_string();
        let t = t.split('=').next().unwrap_or("").trim().to_string();
        let ty = match t.split_once(':') {
            Some((_, ty)) if lang != Lang::Cpp => ty.trim().to_string(),
            _ => {
                let words: Vec<&str> = t.split_whitespace().collect();
                let mods = [
                    "final", "ref", "in", "out", "params", "this", "readonly", "scoped", "const",
                ];
                let kept: Vec<&str> = words[..words.len().saturating_sub(1)]
                    .iter()
                    .filter(|w| !mods.contains(w))
                    .copied()
                    .collect();
                kept.join(" ")
            }
        };
        out.push(ty);
    }
    Some(out)
}

/// Rewrite each annotation `head` matches (`@Property`, `[Property`) and its
/// optional parenthesised arguments, balanced, with `build(name, args)`:
/// `args` are its top-level comma-separated arguments.
pub fn rewrite_annotations(
    text: &str,
    head: &regex::Regex,
    build: impl Fn(&str, &[String]) -> String,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for m in head.find_iter(text) {
        if m.start() < at {
            continue;
        }
        out.push_str(&text[at..m.start()]);
        let mut end = m.end();
        let rest = &text[end..];
        let ws = rest.len() - rest.trim_start().len();
        let mut args = Vec::new();
        if rest[ws..].starts_with('(') {
            let open = end + ws;
            let mut depth = 0i32;
            let mut close = None;
            let mut quote: Option<char> = None;
            for (i, ch) in text[open..].char_indices() {
                match (quote, ch) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, '"' | '\'') => quote = Some(ch),
                    (None, '(' | '[' | '{') => depth += 1,
                    (None, ')' | ']' | '}') => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(open + i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(c) = close {
                args = split_top(&text[open + 1..c]);
                end = c + 1;
            }
        }
        out.push_str(&build(m.as_str(), &args));
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// Split at top-level commas (outside brackets and quotes), trimmed, empty dropped.
pub fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    for ch in s.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '(' | '[' | '{' | '<') => depth += 1,
            (None, ')' | ']' | '}' | '>') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    out.push(cur);
    out.into_iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect()
}

/// For `qedseal doctor`: the tools a built-in adapter needs that do not run
/// here, and how to install them. `None` when everything runs.
pub fn missing_toolchain(lang: Lang, root: &Path, adapter_config: &Value) -> Option<String> {
    let tc = toolchain(lang)?;
    let cx = Cx {
        root: root.to_path_buf(),
        config: adapter_config.clone(),
        settings: RunSettings::default(),
    };
    let mut missing: Vec<&str> = tc
        .version_commands(&cx)
        .into_iter()
        .filter(|(_, argv)| version_of(&cx, argv).is_none())
        .map(|(name, _)| name)
        .collect();
    // Dafny's Go translation runs goimports.
    if lang == Lang::Go && version_of(&cx, &sv(&["sh", "-c", "command -v goimports"])).is_none() {
        let models = crate::scope::git::git(root, &["ls-files", "*.qed.dfy"]).unwrap_or_default();
        if models.lines().any(|l| !l.trim().is_empty()) {
            missing.push("goimports (only for T5 models)");
        }
    }
    (!missing.is_empty())
        .then(|| format!("not found: {}. {}", missing.join(", "), tc.install_hint()))
}

#[cfg(test)]
mod param_tests {
    use super::*;

    #[test]
    fn parameter_types() {
        let java = "package shop;\npublic class Pricing {\n    public static int clamp(final int x, @Nonnull int lo, int hi) {\n        return x;\n    }\n}\n";
        assert_eq!(
            param_types(Lang::Java, java, "Pricing.java", "Pricing.clamp").unwrap(),
            vec!["int", "int", "int"]
        );
        let kt =
            "package shop\n\nfun clamp(x: Int, lo: Int, hi: Long = 3): Int {\n    return x\n}\n";
        assert_eq!(
            param_types(Lang::Kotlin, kt, "Pricing.kt", "clamp").unwrap(),
            vec!["Int", "Int", "Long"]
        );
        let cs = "namespace Shop {\n  public static class Pricing {\n    public static long Clamp(long x, long lo, int[] hi) { return x; }\n  }\n}\n";
        assert_eq!(
            param_types(Lang::CSharp, cs, "Pricing.cs", "Pricing.Clamp").unwrap(),
            vec!["long", "long", "int[]"]
        );
        let sc = "object Pricing {\n  def clamp(x: Int, lo: Int, hi: Int): Int = x\n}\n";
        assert_eq!(
            param_types(Lang::Scala, sc, "Pricing.scala", "Pricing.clamp").unwrap(),
            vec!["Int", "Int", "Int"]
        );
    }
}

#[cfg(test)]
mod missing_tests {
    use super::*;

    fn exit(code: i32, stderr: &str) -> ExecResult {
        ExecResult {
            exit_code: Some(code),
            stdout: String::new(),
            stderr: stderr.into(),
            timed_out: false,
            spawn_error: None,
            duration_ms: 1,
        }
    }

    #[test]
    fn a_missing_dependency_is_never_a_refusal() {
        for (lang, out) in [
            (
                Lang::Ruby,
                "Could not find rake-13.4.2 in locally installed gems (Bundler::GemNotFound)",
            ),
            (
                Lang::Go,
                "clamp_qed_test.go:9:2: no required module provides package pgregory.net/rapid",
            ),
            (
                Lang::Rust,
                "error[E0433]: failed to resolve: use of unresolved module or unlinked crate or module `proptest`",
            ),
            (Lang::Java, "[ERROR] package net.jqwik.api does not exist"),
            (Lang::Elixir, "Unchecked dependencies for environment test:"),
            (Lang::Swift, "error: no such module 'XCTest'"),
        ] {
            assert_eq!(
                run_verdict(lang, &exit(1, out)),
                Verdict::CouldNotTell,
                "{lang:?}"
            );
        }
        assert_eq!(
            run_verdict(Lang::C, &exit(127, "sh: cmake: not found")),
            Verdict::CouldNotTell
        );
        assert_eq!(
            run_verdict(Lang::Ruby, &exit(1, "1 failure")),
            Verdict::Refused
        );
        assert_eq!(
            run_verdict(Lang::C, &exit(2, "clamp.c:3:1: error: expected")),
            Verdict::Refused
        );
    }
}

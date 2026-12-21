//! Go: `go build` and `go vet` (plus golangci-lint or staticcheck when the
//! project configures them), `go test`, rapid properties, and a T5 harness
//! against Dafny's Go translation.

use super::inputs::{Arg, HarnessRun, cases};
use super::{Cx, Model, Ran, Run, Toolchain, runs_for_t5, sv, tool_step};
use crate::core::syntax::{self, Lang};
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::{ArgType, NativeSpec, T5};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;

pub struct Go;

const LINT_CONFIGS: &[&str] = &[
    ".golangci.yml",
    ".golangci.yaml",
    ".golangci.toml",
    ".golangci.json",
];

/// `./pkg/x` for a repo-relative file `pkg/x/y.go`.
fn package_dir(file: &str) -> String {
    match file.rsplit_once('/') {
        Some((d, _)) => format!("./{d}"),
        None => ".".into(),
    }
}

fn names_in(text: &str) -> Vec<String> {
    let re = Regex::new(r"func\s+(Test\w+)\s*\(").expect("regex");
    re.captures_iter(text).map(|c| c[1].to_string()).collect()
}

/// Test function names declared in a spec's property blocks for `function`.
fn test_names(spec: &NativeSpec, function: &str) -> Vec<String> {
    spec.properties_of(function)
        .flat_map(|b| names_in(&b.text))
        .collect()
}

/// Top-level tests `go test -v` reports as passed.
fn passed(_ws: &Path, out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.strip_prefix("--- PASS: ")?.split(' ').next())
        .map(String::from)
        .collect()
}

impl Toolchain for Go {
    fn lang(&self) -> Lang {
        Lang::Go
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        if root.join("go.mod").exists() {
            (true, vec!["go.mod found".into()], json!({}))
        } else {
            (false, vec!["no go.mod".into()], json!({}))
        }
    }

    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        let mut v = vec![("go", sv(&["go", "version"]))];
        if LINT_CONFIGS.iter().any(|c| cx.has(c)) {
            v.push(("golangci-lint", sv(&["golangci-lint", "--version"])));
        }
        v
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut out = vec![
            tool_step(
                cx,
                self,
                Tier::T0,
                "build",
                &Run::new(&["go", "build", "./..."]),
            ),
            tool_step(
                cx,
                self,
                Tier::T0,
                "vet",
                &Run::new(&["go", "vet", "./..."]),
            ),
        ];
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if LINT_CONFIGS.iter().any(|c| cx.has(c)) {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "lint",
                &Run::new(&["golangci-lint", "run", "./..."]),
            ));
        } else if cx.has("staticcheck.conf") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "lint",
                &Run::new(&["staticcheck", "./..."]),
            ));
        } else {
            out.push(super::step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no linter configured (.golangci.yml or staticcheck.conf)",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| Run::new(&["go", "test", "-count=1", "./..."]))
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("[build failed]") || output.contains("[setup failed]")
    }

    fn properties(
        &self,
        cx: &Cx,
        _ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String> {
        let names = test_names(spec, super::short_name(&function.name));
        if names.is_empty() {
            return Err(format!(
                "the properties of {} in {spec_file} declare no `func TestXxx(t *testing.T)`",
                function.name
            ));
        }
        let groups = spec
            .properties_of(super::short_name(&function.name))
            .map(|b| names_in(&b.text))
            .collect();
        let mut run = Run::argv(vec![
            "go".into(),
            "test".into(),
            "-v".into(),
            "-count=1".into(),
            "-run".into(),
            format!("^({})$", names.join("|")),
            package_dir(spec_file),
            "-args".into(),
            format!("-rapid.seed={}", cx.settings.seed),
            format!("-rapid.checks={}", super::runs_for(cx, spec)),
        ]);
        run.ran = Ran::Names(passed, groups);
        Ok(run)
    }

    fn differential(
        &self,
        cx: &Cx,
        ws: &Path,
        f: &FunctionRef,
        t5: &T5,
        model: &Model,
    ) -> Option<Result<HarnessRun, String>> {
        Some(differential(cx, ws, f, t5, model))
    }

    fn install_hint(&self) -> &'static str {
        "Install Go from https://go.dev/dl and add pgregory.net/rapid to go.mod (go get pgregory.net/rapid)"
    }
}

/// Parameter types of a top-level Go function, one per parameter.
fn param_types(source: &str, path: &str, name: &str) -> Option<Vec<String>> {
    let tree = syntax::parse(source, path).ok()?;
    let mut out = None;
    syntax::walk(tree.root_node(), |n| {
        if out.is_some() || n.kind() != "function_declaration" {
            return;
        }
        if n.child_by_field_name("name")
            .map(|c| syntax::text(c, source))
            != Some(name)
        {
            return;
        }
        let Some(params) = n.child_by_field_name("parameters") else {
            return;
        };
        let mut types = Vec::new();
        let mut cursor = params.walk();
        for p in params.named_children(&mut cursor) {
            let ty = p
                .child_by_field_name("type")
                .map(|t| syntax::text(t, source).to_string())
                .unwrap_or_default();
            let mut c2 = p.walk();
            let names = p.children_by_field_name("name", &mut c2).count().max(1);
            types.extend(std::iter::repeat_n(ty, names));
        }
        out = Some(types);
    });
    out
}

fn go_literal(a: &Arg, ty: &str) -> String {
    match a {
        Arg::Int(n) => format!("{ty}({n})"),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => format!(
            "{ty}{{{}}}",
            v.iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn model_literal(a: &Arg) -> String {
    match a {
        Arg::Int(n) => format!("_dafny.IntOfInt64({n})"),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => format!(
            "_dafny.SeqOf({})",
            v.iter()
                .map(|n| format!("_dafny.IntOfInt64({n})"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn copy_rewritten(from: &Path, to: &Path, rewrite: &dyn Fn(&str) -> String) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let p = e.path();
        if e.file_type()?.is_dir() {
            copy_rewritten(&p, &to.join(e.file_name()), rewrite)?;
        } else if p.extension().is_some_and(|x| x == "go") {
            let text = std::fs::read_to_string(&p)?;
            std::fs::write(to.join(e.file_name()), rewrite(&text))?;
        }
    }
    Ok(())
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn differential(
    cx: &Cx,
    ws: &Path,
    f: &FunctionRef,
    t5: &T5,
    model: &Model,
) -> Result<HarnessRun, String> {
    if f.name.contains('.') {
        return Err("T5 in Go covers top-level functions, not methods".into());
    }
    let gomod = std::fs::read_to_string(ws.join("go.mod"))
        .map_err(|e| format!("could not read go.mod: {e}"))?;
    let module = gomod
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("module ")
                .map(|m| m.trim().trim_matches('"').to_string())
        })
        .ok_or("go.mod declares no module")?;
    let src = &model.path;
    let model_go = std::fs::read_to_string(src.join("model.go"))
        .map_err(|e| format!("the Go translation has no model.go: {e}"))?;
    let model_pkg = model_go
        .lines()
        .find_map(|l| l.strip_prefix("package ").map(|p| p.trim().to_string()))
        .ok_or("model.go declares no package")?;
    let base = format!("{module}/qedsealmodel");
    let rewrite = |text: &str| -> String {
        text.replace("\"dafny\"", &format!("\"{base}/dafny\""))
            .replace("\"System_\"", &format!("\"{base}/System_\""))
    };
    let dest = ws.join("qedsealmodel");
    for dir in ["dafny", "System_"] {
        copy_rewritten(&src.join(dir), &dest.join(dir), &rewrite)
            .map_err(|e| format!("could not place the Dafny runtime: {e}"))?;
    }
    std::fs::create_dir_all(dest.join(&model_pkg)).map_err(|e| e.to_string())?;
    std::fs::write(dest.join(&model_pkg).join("model.go"), rewrite(&model_go))
        .map_err(|e| e.to_string())?;

    let source = std::fs::read_to_string(ws.join(&f.file)).map_err(|e| e.to_string())?;
    let package = source
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("package ")
                .map(|p| p.trim().to_string())
        })
        .ok_or("the source file declares no package")?;
    let types = param_types(&source, &f.file, &f.name)
        .ok_or_else(|| format!("could not find func {} in {}", f.name, f.file))?;
    if types.len() != t5.args.len() {
        return Err(format!(
            "{} takes {} parameters but the t5 marker gives {} argument types",
            f.name,
            types.len(),
            t5.args.len()
        ));
    }
    for (ty, a) in types.iter().zip(&t5.args) {
        if matches!(a, ArgType::SeqInt { .. }) && !ty.starts_with("[]") {
            return Err(format!(
                "a seq argument needs a slice parameter, found `{ty}`"
            ));
        }
    }
    let all = cases(&t5.args, cx.settings.seed, runs_for_t5(cx));
    let mfn = capitalize(&model.name);
    let mut body = String::new();
    for (i, c) in all.iter().enumerate() {
        let decls: Vec<String> = c
            .iter()
            .zip(&types)
            .enumerate()
            .map(|(j, (a, ty))| format!("a{j} := {}", go_literal(a, ty)))
            .collect();
        let uses: Vec<String> = (0..c.len()).map(|j| format!("_ = a{j}")).collect();
        let shipped: Vec<String> = (0..c.len()).map(|j| format!("a{j}")).collect();
        let modeled: Vec<String> = c.iter().map(model_literal).collect();
        let guard = match &t5.requires {
            Some(r) => {
                format!("if !({r}) {{ fmt.Printf(\"QEDSEAL\\t%d\\tSKIP\\n\", {i}); return }}\n\t\t")
            }
            None => String::new(),
        };
        body.push_str(&format!(
            "\tfunc() {{\n\t\tdefer func() {{ if r := recover(); r != nil {{ fmt.Printf(\"QEDSEAL\\t%d\\tEXC\\t%v\\n\", {i}, r) }} }}()\n\t\t{}\n\t\t{}\n\t\t{guard}got := fmt.Sprint({}({}))\n\t\twant := fmt.Sprint(qedm.Companion_Default___.{mfn}({}))\n\t\tfmt.Printf(\"QEDSEAL\\t%d\\tOK\\t%s\\t%s\\n\", {i}, got, want)\n\t}}()\n",
            decls.join("; "),
            uses.join("; "),
            f.name,
            shipped.join(", "),
            modeled.join(", ")
        ));
    }
    let harness = format!(
        "package {package}\n\nimport (\n\t\"fmt\"\n\t\"testing\"\n\n\t_dafny \"{base}/dafny\"\n\tqedm \"{base}/{model_pkg}\"\n)\n\nvar _ = _dafny.IntOfInt64\n\nfunc TestQedsealDifferential(t *testing.T) {{\n{body}}}\n"
    );
    let dir = package_dir(&f.file);
    std::fs::write(ws.join(&dir).join("qedseal_differential_test.go"), harness)
        .map_err(|e| e.to_string())?;
    Ok(HarnessRun {
        run: Run::argv(sv(&[
            "go",
            "test",
            "-count=1",
            "-run",
            "^TestQedsealDifferential$",
            "-v",
            &dir,
        ])),
        cases: all,
        output: None,
    })
}

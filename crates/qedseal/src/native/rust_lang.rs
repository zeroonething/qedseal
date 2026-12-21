//! Rust: `cargo check` and `cargo clippy`, `cargo test`, proptest properties,
//! Kani proof harnesses as T4, and a T5 harness against Dafny's Rust
//! translation (Dafny's Rust backend is beta).
//!
//! A spec `src/x.qed.rs` is a module: QEDseal includes it into `src/x.rs` in
//! the workspace copy (`#[cfg(any(test, kani))] #[path = ...] mod
//! __qedseal_spec;`), so it sees the module's private items through
//! `use super::*;`.

use super::inputs::{Arg, HarnessRun, cases};
use super::workspace::exclusive_cache_dir;
use super::{Cx, Model, Ran, Run, Toolchain, runs_for_t5, short_name, step, sv, tool_step};
use crate::core::exec::{tail, tool_verdict};
use crate::core::syntax::{self, Lang};
use crate::core::types::{FunctionRef, RunCommand, StepResult, Tier, Verdict};
use crate::spec::native::{ArgType, Block, NativeSpec, T5};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;

pub struct Rust;

/// The Cargo package that owns a source file: its directory (repo-relative,
/// `.` at the root) and the file's path inside it.
fn package_of(ws: &Path, file: &str) -> Result<(String, String), String> {
    let mut dir = Path::new(file).parent();
    while let Some(d) = dir {
        let manifest = ws.join(d).join("Cargo.toml");
        if std::fs::read_to_string(manifest).is_ok_and(|t| t.contains("[package]")) {
            let inside = Path::new(file).strip_prefix(d).unwrap_or(Path::new(file));
            let dir = if d.as_os_str().is_empty() {
                ".".into()
            } else {
                d.display().to_string()
            };
            return Ok((dir, inside.display().to_string()));
        }
        dir = d.parent();
    }
    Err(format!("no Cargo package owns {file}"))
}

/// Which of a package's targets to test: the library and, when there are
/// binaries, those too, since a module can belong to either.
fn targets(ws: &Path, package: &str) -> Vec<String> {
    let src = ws.join(package).join("src");
    let lib = src.join("lib.rs").exists();
    let bins = src.join("main.rs").exists() || src.join("bin").is_dir();
    let mut out = Vec::new();
    if lib {
        out.push("--lib".to_string());
    }
    if bins || !lib {
        out.push("--bins".to_string());
    }
    out
}

/// A file's module path inside its package: `src/a/b.rs` -> `a::b`; crate
/// roots (`src/lib.rs`, `src/main.rs`, `src/bin/x.rs`) -> ``; `src/a/mod.rs` -> `a`.
fn module_path(file: &str) -> String {
    let rel = file.strip_prefix("src/").unwrap_or(file);
    let rel = rel.strip_suffix(".rs").unwrap_or(rel);
    let mut parts: Vec<&str> = rel.split('/').collect();
    if parts.first() == Some(&"bin") {
        parts.drain(..parts.len().min(2));
    }
    if matches!(parts.last(), Some(&"mod")) || matches!(parts[..], ["lib"] | ["main"]) {
        parts.pop();
    }
    if matches!(parts[..], ["main"]) {
        parts.pop();
    }
    parts.join("::")
}

/// Tests libtest reports as passed, by full path.
fn passed(_ws: &Path, out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("test ")?.strip_suffix(" ... ok"))
        .map(String::from)
        .collect()
}

fn join_path(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("::")
}

/// Append a module to a source file in the workspace.
fn append_module(ws: &Path, file: &str, text: &str) -> Result<(), String> {
    let p = ws.join(file);
    let mut src = std::fs::read_to_string(&p).map_err(|e| format!("could not read {file}: {e}"))?;
    src.push('\n');
    src.push_str(text);
    std::fs::write(&p, src).map_err(|e| e.to_string())
}

fn include_spec(ws: &Path, source: &str, spec_file: &str) -> Result<(), String> {
    let p = ws.join(spec_file);
    append_module(
        ws,
        source,
        &format!(
            "#[cfg(any(test, kani))]\n#[path = {:?}]\nmod __qedseal_spec;\n",
            p.display().to_string()
        ),
    )
}

/// The full test path of each test function in `blocks`: the source module,
/// `__qedseal_spec`, the spec's own modules around the marker, the name.
fn test_paths(spec_src: &str, spec_file: &str, source: &str, blocks: &[&Block]) -> Vec<String> {
    // Only functions marked as tests: a block can hold helpers too.
    let fn_re = Regex::new(
        r"#\[(?:\w+::)*test\b[^\]]*\]\s*(?:(?:#\[[^\]]*\]|//[^\n]*)\s*)*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)",
    )
    .expect("regex");
    let tree = syntax::parse(spec_src, spec_file).ok();
    let base = module_path(source);
    let mut out = Vec::new();
    for b in blocks {
        let mut mods: Vec<String> = Vec::new();
        if let Some(t) = &tree {
            syntax::walk(t.root_node(), |n| {
                if n.kind() == "mod_item"
                    && (n.start_position().row as u32 + 1) < b.line
                    && (n.end_position().row as u32 + 1) > b.line
                    && let Some(name) = n.child_by_field_name("name")
                {
                    mods.push(syntax::text(name, spec_src).to_string());
                }
            });
        }
        for c in fn_re.captures_iter(&b.text) {
            let mut parts: Vec<&str> = vec![base.as_str(), "__qedseal_spec"];
            parts.extend(mods.iter().map(String::as_str));
            parts.push(c.get(1).map_or("", |m| m.as_str()));
            out.push(join_path(&parts));
        }
    }
    out
}

impl Toolchain for Rust {
    fn lang(&self) -> Lang {
        Lang::Rust
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        if root.join("Cargo.toml").exists() {
            (true, vec!["Cargo.toml found".into()], json!({}))
        } else {
            (false, vec!["no Cargo.toml".into()], json!({}))
        }
    }

    fn version_commands(&self, _cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![
            ("cargo", sv(&["cargo", "--version"])),
            ("rustc", sv(&["rustc", "--version"])),
            ("clippy", sv(&["cargo", "clippy", "--version"])),
        ]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut out = vec![tool_step(
            cx,
            self,
            Tier::T0,
            "build",
            &Run::new(&["cargo", "check", "--all-targets", "--quiet"]),
        )];
        let lint = cx
            .cfg_argv("lintCommand")
            .map(Run::argv)
            .unwrap_or_else(|| Run::new(&["cargo", "clippy", "--all-targets", "--quiet"]));
        out.push(tool_step(cx, self, Tier::T0, "clippy", &lint));
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| Run::new(&["cargo", "test", "--quiet"]))
    }

    fn ws_env(&self, cx: &Cx) -> Vec<(String, String)> {
        vec![(
            "CARGO_TARGET_DIR".into(),
            exclusive_cache_dir(&cx.root, "cargo-target")
                .display()
                .to_string(),
        )]
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("error[E") || output.contains("could not compile")
    }

    fn properties(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String> {
        let spec_src = std::fs::read_to_string(ws.join(spec_file)).map_err(|e| e.to_string())?;
        let blocks: Vec<&Block> = spec.properties_of(short_name(&function.name)).collect();
        let (package, inside) = package_of(ws, &function.file)?;
        let groups: Vec<Vec<String>> = blocks
            .iter()
            .map(|b| test_paths(&spec_src, spec_file, &inside, &[*b]))
            .collect();
        if groups.iter().any(Vec::is_empty) {
            return Err(format!(
                "a property of {} in {spec_file} declares no test function",
                function.name
            ));
        }
        include_spec(ws, &function.file, spec_file)?;
        let mut argv = sv(&["cargo", "test"]);
        argv.extend(targets(ws, &package));
        argv.extend(sv(&["--", "--exact"]));
        argv.extend(groups.iter().flatten().cloned());
        let mut run = Run::argv(argv);
        run.cwd = package;
        run.ran = Ran::Names(passed, groups);
        run.env = vec![
            (
                "PROPTEST_CASES".into(),
                super::runs_for(cx, spec).to_string(),
            ),
            ("PROPTEST_RNG_SEED".into(), cx.settings.seed.to_string()),
            ("PROPTEST_DISABLE_FAILURE_PERSISTENCE".into(), "1".into()),
        ];
        run.env.extend(self.ws_env(cx));
        Ok(run)
    }

    fn t4(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Option<Vec<StepResult>> {
        Some(vec![kani(self, cx, ws, spec_file, spec, function)])
    }

    fn differential(
        &self,
        cx: &Cx,
        ws: &Path,
        f: &FunctionRef,
        t5: &T5,
        model: &Model,
    ) -> Option<Result<HarnessRun, String>> {
        Some(differential(self, cx, ws, f, t5, model))
    }

    fn install_hint(&self) -> &'static str {
        "Install Rust with rustup (https://rustup.rs) and add proptest as a dev-dependency (cargo add --dev proptest); T4 needs Kani (cargo install --locked kani-verifier && cargo kani setup)"
    }
}

fn kani(
    tc: &Rust,
    cx: &Cx,
    ws: &Path,
    spec_file: &str,
    spec: &NativeSpec,
    f: &FunctionRef,
) -> StepResult {
    let fn_re = Regex::new(r"\bfn\s+(\w+)\s*\(").expect("regex");
    let harnesses: Vec<String> = spec
        .proofs_of(short_name(&f.name))
        .flat_map(|b| {
            fn_re
                .captures_iter(&b.text)
                .map(|c| c[1].to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    if harnesses.is_empty() {
        return step(
            Tier::T4,
            "kani",
            Verdict::Refused,
            format!(
                "{spec_file} opts {} in to T4 but has no `qedseal: proof {}` block with a #[kani::proof] fn",
                f.name,
                short_name(&f.name)
            ),
        );
    }
    if let Err(why) = include_spec(ws, &f.file, spec_file) {
        return step(Tier::T4, "kani", Verdict::CouldNotTell, why);
    }
    let mut argv = sv(&["cargo", "kani", "--output-format", "terse"]);
    for h in &harnesses {
        argv.push("--harness".into());
        argv.push(h.clone());
    }
    let mut run = Run::argv(argv);
    run.cwd = match package_of(ws, &f.file) {
        Ok((dir, _)) => dir,
        Err(why) => return step(Tier::T4, "kani", Verdict::CouldNotTell, why),
    };
    let r = run.exec(ws, cx.timeout());
    let out = format!("{}\n{}", r.stdout, r.stderr);
    let proven = out.matches("VERIFICATION:- SUCCESSFUL").count();
    let unwinding = out.contains("unwinding assertion") && out.contains("FAILURE");
    let verdict = if r.timed_out || r.spawn_error.is_some() {
        Verdict::CouldNotTell
    } else if r.exit_code == Some(0)
        && proven >= harnesses.len()
        && !out.contains("VERIFICATION:- FAILED")
    {
        Verdict::Accepted
    } else if unwinding {
        Verdict::CouldNotTell
    } else if out.contains("VERIFICATION:- FAILED") {
        Verdict::Refused
    } else {
        // Kani did not report a verdict: a build error or a missing Kani.
        match tool_verdict(&r) {
            Verdict::Refused if tc.compile_error(&out) => Verdict::Refused,
            Verdict::Refused => Verdict::CouldNotTell,
            v => v,
        }
    };
    let summary = match verdict {
        Verdict::Accepted => format!(
            "Kani proved {} harness(es) for {}: {}",
            harnesses.len(),
            f.name,
            harnesses.join(", ")
        ),
        Verdict::Refused if out.contains("VERIFICATION:- FAILED") => {
            format!(
                "Kani found a failing input for {}:\n{}",
                f.name,
                tail(&failed_checks(&out), 12)
            )
        }
        Verdict::Refused => format!(
            "the Kani harnesses do not compile:\n{}",
            tail(out.trim(), 12)
        ),
        _ if unwinding => format!(
            "Kani hit its unwinding bound before covering every case of {}: add #[kani::unwind(n)]",
            f.name
        ),
        _ if r.timed_out => format!(
            "Kani did not finish within {}s",
            cx.settings.step_timeout_ms / 1000
        ),
        _ => format!(
            "Kani could not run: {}. Install it with cargo install --locked kani-verifier && cargo kani setup",
            r.spawn_error.clone().unwrap_or_else(|| tail(out.trim(), 4))
        ),
    };
    let mut s = step(Tier::T4, "kani", verdict, summary);
    s.details.insert("harnesses".into(), json!(harnesses));
    s.command = Some(RunCommand {
        argv: run.argv.clone(),
        cwd: ".".into(),
        timeout_ms: cx.settings.step_timeout_ms,
    });
    s.duration_ms = Some(r.duration_ms);
    s
}

fn failed_checks(out: &str) -> String {
    out.lines()
        .filter(|l| l.contains("FAILURE") || l.contains("Failed Checks") || l.contains("Check "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parameter types of `fn name(...)` in a Rust source file.
fn param_types(source: &str, path: &str, name: &str) -> Option<Vec<String>> {
    let tree = syntax::parse(source, path).ok()?;
    let mut out = None;
    syntax::walk(tree.root_node(), |n| {
        if out.is_some() || n.kind() != "function_item" {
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
            if p.kind() == "parameter"
                && let Some(t) = p.child_by_field_name("type")
            {
                types.push(syntax::text(t, source).to_string());
            }
        }
        out = Some(types);
    });
    out
}

fn shipped_literal(a: &Arg, ty: &str) -> String {
    match a {
        Arg::Int(n) => format!("{n} as {ty}"),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => {
            let items = v
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            if ty.starts_with('&') {
                format!("&[{items}]")
            } else {
                format!("vec![{items}]")
            }
        }
    }
}

fn model_literal(a: &Arg) -> String {
    match a {
        Arg::Int(n) => format!("&::dafny_runtime::int!({n}i64)"),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => format!(
            "&::dafny_runtime::seq![{}]",
            v.iter()
                .map(|n| format!("::dafny_runtime::int!({n}i64)"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn differential(
    tc: &Rust,
    cx: &Cx,
    ws: &Path,
    f: &FunctionRef,
    t5: &T5,
    model: &Model,
) -> Result<HarnessRun, String> {
    if f.name.contains('.') {
        return Err("T5 in Rust covers free functions, not methods".into());
    }
    let model_rs = model.path.join("src").join("model.rs");
    let runtime = model.path.join("runtime");
    if !model_rs.exists() || !runtime.join("Cargo.toml").exists() {
        return Err(format!(
            "Dafny's Rust translation is incomplete in {}",
            model.path.display()
        ));
    }
    let source = std::fs::read_to_string(ws.join(&f.file)).map_err(|e| e.to_string())?;
    let types = param_types(&source, &f.file, &f.name)
        .ok_or_else(|| format!("could not find fn {} in {}", f.name, f.file))?;
    if types.len() != t5.args.len() {
        return Err(format!(
            "{} takes {} parameters but the t5 marker gives {} argument types",
            f.name,
            types.len(),
            t5.args.len()
        ));
    }
    for (ty, a) in types.iter().zip(&t5.args) {
        if matches!(a, ArgType::SeqInt { .. }) && !(ty.starts_with("&[") || ty.starts_with("Vec<"))
        {
            return Err(format!(
                "a seq argument needs a slice or Vec parameter, found `{ty}`"
            ));
        }
    }
    // The Dafny runtime as a dev-dependency of the workspace copy.
    let (package, inside) = package_of(ws, &f.file)?;
    let manifest = ws.join(&package).join("Cargo.toml");
    let mut toml = std::fs::read_to_string(&manifest).map_err(|e| e.to_string())?;
    let dep = format!(
        "dafny_runtime = {{ path = {:?} }}\n",
        runtime.display().to_string()
    );
    if let Some(i) = toml.find("[dev-dependencies]") {
        let at = i + "[dev-dependencies]".len();
        toml.insert_str(at, &format!("\n{dep}"));
    } else {
        toml.push_str(&format!("\n[dev-dependencies]\n{dep}"));
    }
    std::fs::write(&manifest, toml).map_err(|e| e.to_string())?;
    let all = cases(&t5.args, cx.settings.seed, runs_for_t5(cx));
    let mut body = String::new();
    for (i, c) in all.iter().enumerate() {
        let decls: Vec<String> = c
            .iter()
            .zip(&types)
            .enumerate()
            .map(|(j, (a, ty))| format!("let a{j} = {};", shipped_literal(a, ty)))
            .collect();
        let args: Vec<String> = (0..c.len()).map(|j| format!("a{j}.clone()")).collect();
        let margs: Vec<String> = c.iter().map(model_literal).collect();
        let guard = t5.requires.clone().unwrap_or_else(|| "true".into());
        body.push_str(&format!(
            "    {{ {} #[allow(unused_parens)] if !({guard}) {{ println!(\"QEDSEAL\\t{i}\\tSKIP\"); }} else {{ qed_case({i}, &|| (format!(\"{{:?}}\", {}({})), format!(\"{{}}\", ::dafny_runtime::DafnyPrintWrapper(&super::__qedseal_model::_module::_default::{}({}))))); }} }}\n",
            decls.join(" "),
            f.name,
            args.join(", "),
            model.name,
            margs.join(", ")
        ));
    }
    let harness = format!(
        "#[cfg(test)]\n#[path = {:?}]\nmod __qedseal_model;\n#[cfg(test)]\n#[allow(clippy::all, unused)]\nmod __qedseal_differential {{\n    use super::*;\n    fn qed_case(i: usize, f: &dyn Fn() -> (String, String)) {{\n        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {{\n            Ok((a, b)) => println!(\"QEDSEAL\\t{{i}}\\tOK\\t{{a}}\\t{{b}}\"),\n            Err(e) => println!(\"QEDSEAL\\t{{i}}\\tEXC\\t{{}}\", e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default()),\n        }}\n    }}\n    #[test]\n    fn qedseal_differential() {{\n{body}    }}\n}}\n",
        model_rs.display().to_string()
    );
    append_module(ws, &f.file, &harness)?;
    let path = join_path(&[
        &module_path(&inside),
        "__qedseal_differential",
        "qedseal_differential",
    ]);
    let mut argv = sv(&["cargo", "test", "--quiet"]);
    argv.extend(targets(ws, &package));
    argv.extend(sv(&[
        "--",
        "--exact",
        &path,
        "--nocapture",
        "--test-threads=1",
    ]));
    let mut run = Run::argv(argv);
    run.cwd = package;
    run.env = tc.ws_env(cx);
    Ok(HarnessRun {
        run,
        cases: all,
        output: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_paths() {
        assert_eq!(module_path("src/lib.rs"), "");
        assert_eq!(module_path("src/pricing.rs"), "pricing");
        assert_eq!(module_path("src/shop/mod.rs"), "shop");
        assert_eq!(module_path("src/shop/cart.rs"), "shop::cart");
        assert_eq!(module_path("src/main.rs"), "");
        assert_eq!(module_path("src/bin/tool.rs"), "");
        assert_eq!(module_path("src/bin/tool/main.rs"), "");
    }

    #[test]
    fn test_paths_follow_spec_modules() {
        let spec = "use super::*;\n// qedseal: runs=10\n#[cfg(test)]\nmod properties {\n    use super::*;\n    proptest! {\n        // qedseal: property clamp \"in range\"\n        #[test]\n        fn in_range(x in 0i64..9) { prop_assert!(true); }\n    }\n}\n";
        let s = crate::spec::native::parse_native(Lang::Rust, "src/pricing.qed.rs", spec).unwrap();
        let blocks: Vec<&Block> = s.properties_of("clamp").collect();
        assert_eq!(
            test_paths(spec, "src/pricing.qed.rs", "src/pricing.rs", &blocks),
            vec!["pricing::__qedseal_spec::properties::in_range"]
        );
    }
}

//! C# on .NET: `dotnet build` (with the analyzers the projects configure),
//! `dotnet test`, FsCheck properties (QEDseal writes `MaxTest` and `Replay`
//! into each `[Property]` of its working copy), and a T5 harness against
//! Dafny's C# translation.
//!
//! A spec `X.qed.cs` sits beside the source and is kept out of the shipped
//! assembly by `DefaultItemExcludes` in Directory.Build.props (`qedseal init`
//! adds it); QEDseal compiles it into the test project of its working copy.

use super::inputs::{Arg, HarnessRun, SplitMix, cases};
use super::{Cx, Model, Ran, Run, Toolchain, runs_for_t5, short_name, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::{NativeSpec, T5};
use regex::Regex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct DotNet;

/// The MSBuild line that keeps specs out of the shipped assembly.
pub const EXCLUDE: &str =
    "<DefaultItemExcludes>$(DefaultItemExcludes);**/*.qed.cs</DefaultItemExcludes>";

/// Make sure Directory.Build.props keeps `*.qed.cs` specs out of every
/// project's default items. Returns true when it changed the file.
pub fn ensure_spec_exclusion(root: &Path) -> std::io::Result<bool> {
    let path = root.join("Directory.Build.props");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if text.contains("*.qed.cs") {
        return Ok(false);
    }
    let group = format!(
        "  <!-- QEDseal specs (*.qed.cs) are test code, never part of a shipped assembly. -->\n  <PropertyGroup>\n    {EXCLUDE}\n  </PropertyGroup>\n"
    );
    let out = match text.rfind("</Project>") {
        Some(at) => {
            let mut t = text.clone();
            t.insert_str(at, &group);
            t
        }
        None => format!("<Project>\n{group}</Project>\n"),
    };
    std::fs::write(path, out)?;
    Ok(true)
}

fn dotnet(args: &[&str]) -> Run {
    let mut r = Run::new(&["dotnet"]);
    r.argv.extend(args.iter().map(|s| s.to_string()));
    r.env = vec![
        ("DOTNET_CLI_TELEMETRY_OPTOUT".into(), "1".into()),
        ("DOTNET_NOLOGO".into(), "1".into()),
        ("DOTNET_SKIP_FIRST_TIME_EXPERIENCE".into(), "1".into()),
    ];
    r
}

fn files_with_ext(root: &Path, ext: &str, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(
                name.as_str(),
                "bin" | "obj" | ".git" | "node_modules" | ".qedseal"
            ) {
                files_with_ext(&p, ext, depth + 1, out);
            }
        } else if name.ends_with(ext) {
            out.push(p);
        }
    }
}

/// The test project: a .csproj that references Microsoft.NET.Test.Sdk.
fn test_project(root: &Path) -> Option<PathBuf> {
    let mut all = Vec::new();
    files_with_ext(root, ".csproj", 0, &mut all);
    all.sort();
    all.into_iter()
        .find(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("Microsoft.NET.Test.Sdk")))
}

/// Add `<Compile Include="...">` items to a project file.
fn include(project: &Path, files: &[PathBuf]) -> Result<(), String> {
    let text = std::fs::read_to_string(project).map_err(|e| e.to_string())?;
    let items: String = files
        .iter()
        .map(|f| format!("    <Compile Include=\"{}\" />\n", f.display()))
        .collect();
    let at = text
        .rfind("</Project>")
        .ok_or("the test project has no </Project>")?;
    let mut out = text.clone();
    out.insert_str(at, &format!("  <ItemGroup>\n{items}  </ItemGroup>\n"));
    std::fs::write(project, out).map_err(|e| e.to_string())
}

/// Rewrite every FsCheck `[Property(...)]` to run with this seed and count.
pub fn pin_properties(spec: &str, seed: u64, runs: u32) -> String {
    let mut rng = SplitMix::new(seed);
    let s = rng.next_u64() >> 33;
    let g = (rng.next_u64() >> 33) | 1;
    let head = Regex::new(r"\[\s*Property\b").expect("regex");
    super::rewrite_annotations(spec, &head, |m, args| {
        let mut out = vec![format!("MaxTest = {runs}"), format!("Replay = \"{s},{g}\"")];
        out.extend(
            args.iter()
                .filter(|a| {
                    !matches!(
                        a.split('=').next().unwrap_or("").trim(),
                        "MaxTest" | "Replay" | "QuietOnSuccess"
                    )
                })
                .cloned(),
        );
        format!("{m}({})", out.join(", "))
    })
}

fn namespace_of(source: &str) -> Option<String> {
    Regex::new(r"(?m)^\s*namespace\s+([\w.]+)")
        .ok()?
        .captures(source)
        .map(|c| c[1].to_string())
}

/// Tests the console logger reports as passed, by full name.
fn passed(_ws: &Path, out: &str) -> Vec<String> {
    let re = Regex::new(r"(?m)^\s*Passed\s+([\w.+]+)").expect("regex");
    re.captures_iter(out).map(|c| c[1].to_string()).collect()
}

impl Toolchain for DotNet {
    fn lang(&self) -> Lang {
        Lang::CSharp
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let mut found = Vec::new();
        files_with_ext(root, ".csproj", 0, &mut found);
        if found.is_empty() {
            return (false, vec!["no .csproj".into()], json!({}));
        }
        let mut reasons = vec![format!("{} C# project(s) found", found.len())];
        if test_project(root).is_none() {
            reasons.push("no test project (Microsoft.NET.Test.Sdk) yet: specs need one".into());
        }
        (true, reasons, json!({}))
    }

    fn version_commands(&self, _cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![("dotnet", sv(&["dotnet", "--version"]))]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut out = vec![tool_step(
            cx,
            self,
            Tier::T0,
            "build",
            &dotnet(&["build", "-nologo", "-v", "q"]),
        )];
        match cx.cfg_argv("lintCommand") {
            Some(lint) => out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint))),
            None => out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "analyzers run inside dotnet build; set adapterConfig.lintCommand for another linter",
            )),
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| dotnet(&["test", "-nologo", "-v", "q"]))
    }

    fn tests_cover_spec(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("error CS") || output.contains("Build FAILED")
    }

    fn properties(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String> {
        let project = test_project(ws).ok_or(
            "no test project (a .csproj referencing Microsoft.NET.Test.Sdk) to run the spec in",
        )?;
        let short = short_name(&function.name);
        let blocks: Vec<_> = spec.properties_of(short).collect();
        let text = std::fs::read_to_string(ws.join(spec_file)).map_err(|e| e.to_string())?;
        let ns = namespace_of(&text)
            .map(|n| format!("{n}."))
            .unwrap_or_default();
        // The [Property] methods of each block, by full name.
        let head = Regex::new(r"\[\s*Property\b").expect("regex");
        let groups: Vec<Vec<String>> = super::block_functions(&text, spec_file, &blocks)
            .into_iter()
            .map(|fs| {
                fs.into_iter()
                    .filter(|f| head.is_match(&f.text))
                    .map(|f| format!("{ns}{}", f.name))
                    .collect()
            })
            .collect();
        if groups.iter().any(Vec::is_empty) {
            return Err(format!(
                "a property of {} in {spec_file} declares no [Property] method",
                function.name
            ));
        }
        let path = ws.join(spec_file);
        std::fs::write(
            &path,
            pin_properties(&text, cx.settings.seed, super::runs_for(cx, spec)),
        )
        .map_err(|e| e.to_string())?;
        include(&project, &[path])?;
        let filter = groups
            .iter()
            .flatten()
            .map(|m| format!("FullyQualifiedName={m}"))
            .collect::<Vec<_>>()
            .join("|");
        let proj = project
            .strip_prefix(ws)
            .unwrap_or(&project)
            .display()
            .to_string();
        let mut run = dotnet(&[
            "test",
            &proj,
            "-nologo",
            "-v",
            "q",
            "--logger",
            "console;verbosity=normal",
            "--filter",
            &filter,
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
        "Install the .NET SDK (8 or newer) from https://dot.net and add FsCheck.Xunit to the test project"
    }
}

fn cs_literal(a: &Arg, ty: &str) -> Result<String, String> {
    let t = ty.trim();
    let list = |v: &[i64], suffix: &str| {
        v.iter()
            .map(|n| format!("{n}{suffix}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(match (a, t) {
        (Arg::Int(n), "int" | "short" | "byte" | "sbyte" | "Int32" | "Int16") => {
            format!("({t}){n}")
        }
        (Arg::Int(n), "long" | "Int64") => format!("{n}L"),
        (Arg::Int(n), "BigInteger" | "System.Numerics.BigInteger") => {
            format!("new System.Numerics.BigInteger({n}L)")
        }
        (Arg::Bool(b), "bool" | "Boolean") => b.to_string(),
        (Arg::Seq(v), "int[]") => format!("new int[] {{ {} }}", list(v, "")),
        (Arg::Seq(v), "long[]") => format!("new long[] {{ {} }}", list(v, "L")),
        (Arg::Seq(v), "List<int>" | "IList<int>" | "IReadOnlyList<int>" | "IEnumerable<int>") => {
            format!("new List<int> {{ {} }}", list(v, ""))
        }
        _ => {
            return Err(format!(
                "QEDseal cannot pass a Dafny {} as a C# `{t}`",
                match a {
                    Arg::Int(_) => "int",
                    Arg::Bool(_) => "bool",
                    Arg::Seq(_) => "seq<int>",
                }
            ));
        }
    })
}

fn model_literal(a: &Arg) -> String {
    match a {
        Arg::Int(n) => format!("new System.Numerics.BigInteger({n}L)"),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => format!(
            "Dafny.Sequence<System.Numerics.BigInteger>.FromElements({})",
            v.iter()
                .map(|n| format!("new System.Numerics.BigInteger({n}L)"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn differential(
    cx: &Cx,
    ws: &Path,
    f: &FunctionRef,
    t5: &T5,
    model: &Model,
) -> Result<HarnessRun, String> {
    if !f.name.contains('.') {
        return Err("a C# method lives in a class".into());
    }
    let project = test_project(ws).ok_or("no test project to run the differential harness in")?;
    let source = std::fs::read_to_string(ws.join(&f.file)).map_err(|e| e.to_string())?;
    let ns = namespace_of(&source)
        .map(|n| format!("{n}."))
        .unwrap_or_default();
    let types = super::param_types(Lang::CSharp, &source, &f.file, &f.name)
        .ok_or_else(|| format!("could not find {} in {}", f.name, f.file))?;
    if types.len() != t5.args.len() {
        return Err(format!(
            "{} takes {} parameters but the t5 marker gives {} argument types",
            f.name,
            types.len(),
            t5.args.len()
        ));
    }
    let all = cases(&t5.args, cx.settings.seed, runs_for_t5(cx));
    let out_file = ws.join(".qedseal-differential.txt");
    let guard = t5.requires.clone().unwrap_or_else(|| "true".into());
    let mut body = String::new();
    for (i, c) in all.iter().enumerate() {
        let mut decls = Vec::new();
        for (j, (a, ty)) in c.iter().zip(&types).enumerate() {
            decls.push(format!("{ty} a{j} = {};", cs_literal(a, ty)?));
        }
        let shipped: Vec<String> = (0..c.len()).map(|j| format!("a{j}")).collect();
        let margs: Vec<String> = c.iter().map(model_literal).collect();
        body.push_str(&format!(
            "        {{\n            {}\n            if (!({guard})) {{ o.Append(\"QEDSEAL\\t{i}\\tSKIP\\n\"); }} else {{ try {{\n                o.Append(\"QEDSEAL\\t{i}\\tOK\\t\" + Str(global::{ns}{}({})) + \"\\t\" + Str(global::_module.__default.{}({})) + \"\\n\");\n            }} catch (Exception e) {{ o.Append(\"QEDSEAL\\t{i}\\tEXC\\t\" + e.GetType().Name + \": \" + e.Message.Replace('\\n', ' ') + \"\\n\"); }} }}\n        }}\n",
            decls.join("\n            "), f.name, shipped.join(", "), model.name, margs.join(", ")
        ));
    }
    let harness = format!(
        "using System.Text;\nusing Xunit;\n\nnamespace QedSeal;\n\npublic class QedsealDifferential\n{{\n    static string Str(object? o) => o switch\n    {{\n        System.Collections.IEnumerable e when o is not string => \"[\" + string.Join(\", \", e.Cast<object>()) + \"]\",\n        bool b => b ? \"true\" : \"false\",\n        _ => o?.ToString() ?? \"null\",\n    }};\n\n    [Fact]\n    public void Differential()\n    {{\n        var o = new StringBuilder();\n{body}        System.IO.File.WriteAllText({:?}, o.ToString());\n    }}\n}}\n",
        out_file.display().to_string()
    );
    let harness_path = ws.join(".qedseal-differential.cs");
    std::fs::write(&harness_path, harness).map_err(|e| e.to_string())?;
    include(&project, &[model.path.clone(), harness_path])?;
    let proj = project
        .strip_prefix(ws)
        .unwrap_or(&project)
        .display()
        .to_string();
    Ok(HarnessRun {
        run: dotnet(&[
            "test",
            &proj,
            "-nologo",
            "-v",
            "q",
            "--filter",
            "FullyQualifiedName=QedSeal.QedsealDifferential.Differential",
        ]),
        cases: all,
        output: Some(out_file),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_are_pinned() {
        let out = pin_properties(
            "[Property]\npublic bool A(int x) => true;\n[ Property(MaxTest = 5, Arbitrary = new[] { typeof(G) })]",
            1,
            300,
        );
        assert!(
            out.starts_with("[Property(MaxTest = 300, Replay = \""),
            "{out}"
        );
        assert!(out.contains("[ Property(MaxTest = 300, Replay = "), "{out}");
        assert!(out.ends_with("Arbitrary = new[] { typeof(G) })]"), "{out}");
    }
}

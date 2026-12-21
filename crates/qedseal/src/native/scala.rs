//! Scala on sbt (Play, Akka/Pekko and plain projects): `Test/compile`,
//! scalafmt or scalafix when the build has them, `sbt test`, ScalaCheck
//! properties, and a T5 harness against Dafny's Java translation.
//!
//! Work in a workspace copy goes through one sbt server (`sbt --client`), so
//! each mutant costs a compile and a test run rather than an sbt start.

use super::inputs::{Arg, HarnessRun, cases};
use super::jvm::{model_java_literal, package_of};
use super::{Cx, Model, Ran, Run, Toolchain, runs_for_t5, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::{NativeSpec, T5};
use serde_json::{Value, json};
use std::path::Path;

pub struct Scala;

fn sbt(args: &[&str]) -> Run {
    let mut v = sv(&["sbt", "-batch", "--no-colors"]);
    v.extend(args.iter().map(|s| s.to_string()));
    Run::argv(v)
}

fn client(cmd: &str) -> Run {
    Run::argv(sv(&["sbt", "--client", "--no-colors", cmd]))
}

fn plugins(root: &Path) -> String {
    std::fs::read_to_string(root.join("project/plugins.sbt")).unwrap_or_default()
}

/// How many properties sbt reports as passed: `Passed: Total 3, ..., Passed 3`.
fn passed(out: &str) -> usize {
    regex::Regex::new(r"Passed: Total \d+.*, Passed (\d+)")
        .expect("regex")
        .captures_iter(out)
        .filter_map(|c| c[1].parse::<usize>().ok())
        .sum()
}

impl Toolchain for Scala {
    fn lang(&self) -> Lang {
        Lang::Scala
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let ok = root.join("build.sbt").exists();
        (
            ok,
            vec![
                if ok {
                    "build.sbt found"
                } else {
                    "no build.sbt"
                }
                .into(),
            ],
            json!({}),
        )
    }

    fn version_commands(&self, _cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![
            ("java", sv(&["java", "-version"])),
            ("sbt", sv(&["sbt", "--script-version"])),
        ]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut out = vec![tool_step(
            cx,
            self,
            Tier::T0,
            "compile",
            &sbt(&["Test/compile"]),
        )];
        let p = plugins(&cx.root);
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if p.contains("sbt-scalafmt") && cx.has(".scalafmt.conf") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "scalafmt",
                &sbt(&["scalafmtCheckAll"]),
            ));
        } else if p.contains("sbt-scalafix") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "scalafix",
                &sbt(&["scalafixAll --check"]),
            ));
        } else {
            out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no scalafmt or scalafix in project/plugins.sbt",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| sbt(&["test"]))
    }

    fn test_command_ws(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| client("test"))
    }

    fn ws_finish(&self, ws: &Path) {
        let _ = client("shutdown").exec(ws, std::time::Duration::from_secs(60));
    }

    fn tests_cover_spec(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("Compilation failed") || output.contains("compileIncremental")
    }

    fn properties(
        &self,
        _cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String> {
        let text = std::fs::read_to_string(ws.join(spec_file)).map_err(|e| e.to_string())?;
        let object = regex::Regex::new(r"\bobject\s+(\w+)\s+extends\s+Properties")
            .expect("regex")
            .captures(&text)
            .map(|c| c[1].to_string())
            .ok_or_else(|| format!("{spec_file} declares no `object ... extends Properties`"))?;
        let fqn = match package_of(&text) {
            Some(p) => format!("{p}.{object}"),
            None => object,
        };
        let mut run = client(&format!("testOnly {fqn}"));
        run.ran = Ran::Count(
            passed,
            spec.properties_of(super::short_name(&function.name))
                .count(),
        );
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
        "Install a JDK (17 or newer) and sbt, and add ScalaCheck as a test dependency"
    }
}

fn scala_literal(a: &Arg, ty: &str) -> Result<String, String> {
    let t = ty.trim();
    let list = |v: &[i64], suffix: &str| {
        v.iter()
            .map(|n| format!("{n}{suffix}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(match (a, t) {
        (Arg::Int(n), "Int") => n.to_string(),
        (Arg::Int(n), "Long") => format!("{n}L"),
        (Arg::Int(n), "BigInt") => format!("BigInt({n}L)"),
        (Arg::Bool(b), "Boolean") => b.to_string(),
        (
            Arg::Seq(v),
            "List[Int]" | "Seq[Int]" | "Vector[Int]" | "Array[Int]" | "IndexedSeq[Int]",
        ) => {
            let c = t.split('[').next().unwrap_or("List");
            format!("{c}({})", list(v, ""))
        }
        (Arg::Seq(v), "List[Long]" | "Seq[Long]" | "Vector[Long]" | "Array[Long]") => {
            let c = t.split('[').next().unwrap_or("List");
            format!("{c}({})", list(v, "L"))
        }
        _ => return Err(format!("QEDseal cannot pass this input as a Scala `{t}`")),
    })
}

fn differential(
    cx: &Cx,
    ws: &Path,
    f: &FunctionRef,
    t5: &T5,
    model: &Model,
) -> Result<HarnessRun, String> {
    let source = std::fs::read_to_string(ws.join(&f.file)).map_err(|e| e.to_string())?;
    let pkg = package_of(&source)
        .map(|p| format!("{p}."))
        .unwrap_or_default();
    let types = super::param_types(Lang::Scala, &source, &f.file, &f.name)
        .ok_or_else(|| format!("could not find {} in {}", f.name, f.file))?;
    if types.len() != t5.args.len() {
        return Err(format!(
            "{} takes {} parameters but the t5 marker gives {} argument types",
            f.name,
            types.len(),
            t5.args.len()
        ));
    }
    for dir in ["_System", "dafny"] {
        copy_java(&model.path.join(dir), &ws.join("src/test/java").join(dir))
            .map_err(|e| format!("could not place the Dafny runtime: {e}"))?;
    }
    let all = cases(&t5.args, cx.settings.seed, runs_for_t5(cx));
    let out_file = ws.join(".qedseal-differential.txt");
    let guard = t5.requires.clone().unwrap_or_else(|| "true".into());
    let mut body = String::new();
    for (i, c) in all.iter().enumerate() {
        let mut decls = Vec::new();
        for (j, (a, ty)) in c.iter().zip(&types).enumerate() {
            decls.push(format!("val a{j}: {ty} = {}", scala_literal(a, ty)?));
        }
        let shipped: Vec<String> = (0..c.len()).map(|j| format!("a{j}")).collect();
        let margs: Vec<String> = c.iter().map(model_java_literal).collect();
        body.push_str(&format!(
            "    locally {{\n      {}\n      if (!({guard})) out.append(\"QEDSEAL\\t{i}\\tSKIP\\n\") else try {{\n        out.append(\"QEDSEAL\\t{i}\\tOK\\t\" + qedStr({pkg}{}({})) + \"\\t\" + qedStr(_System.__default.{}({})) + \"\\n\")\n      }} catch {{ case e: Throwable => out.append(\"QEDSEAL\\t{i}\\tEXC\\t\" + e + \"\\n\") }}\n    }}\n",
            decls.join("\n      "), f.name, shipped.join(", "), model.name, margs.join(", ")
        ));
    }
    let harness = format!(
        "package qedseal\n\nobject QedsealDifferential {{\n  def qedStr(o: Any): String = o match {{\n    case a: Array[?] => a.mkString(\"[\", \", \", \"]\")\n    case s: Iterable[?] => s.mkString(\"[\", \", \", \"]\")\n    case x => String.valueOf(x)\n  }}\n\n  def main(args: Array[String]): Unit = {{\n    val out: StringBuilder = new StringBuilder\n{body}    java.nio.file.Files.writeString(java.nio.file.Path.of({:?}), out.toString)\n  }}\n}}\n",
        out_file.display().to_string()
    );
    let path = ws.join("src/test/scala/qedseal/QedsealDifferential.scala");
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&path, harness).map_err(|e| e.to_string())?;
    Ok(HarnessRun {
        run: client("Test/runMain qedseal.QedsealDifferential"),
        cases: all,
        output: Some(out_file),
    })
}

fn copy_java(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            copy_java(&e.path(), &to.join(e.file_name()))?;
        } else if e.path().extension().is_some_and(|x| x == "java") {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

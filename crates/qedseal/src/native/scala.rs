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

/// The `Properties` objects that hold `blocks`, and each block's properties
/// as ScalaCheck reports them: `Pricing.within range` for
/// `property("within range")` in `object X extends Properties("Pricing")`.
fn targets(
    text: &str,
    spec_file: &str,
    blocks: &[&crate::spec::native::Block],
) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let tree = crate::core::syntax::parse(text, spec_file).map_err(|e| e.message)?;
    let head = regex::Regex::new(r#"\bobject\s+(\w+)\s+extends\s+Properties\s*\(\s*"([^"]+)""#)
        .expect("regex");
    let prop = regex::Regex::new(r#"\bproperty(?:WithSeed)?\s*\(\s*"([^"]+)""#).expect("regex");
    // (first line, last line, object, ScalaCheck name)
    let mut objects: Vec<(u32, u32, String, String)> = Vec::new();
    crate::core::syntax::walk(tree.root_node(), |n| {
        if n.kind() == "object_definition"
            && let Some(c) = head.captures(crate::core::syntax::text(n, text))
            && c.get(0).is_some_and(|m| m.start() == 0)
        {
            objects.push((
                crate::core::syntax::start_line(n),
                crate::core::syntax::end_line(n),
                c[1].to_string(),
                c[2].to_string(),
            ));
        }
    });
    let mut used: Vec<String> = Vec::new();
    let mut groups: Vec<Vec<String>> = Vec::new();
    for b in blocks {
        let (_, _, object, name) = objects
            .iter()
            .find(|(from, to, _, _)| *from < b.line && b.line < *to)
            .ok_or_else(|| {
                format!(
                    "property \"{}\" in {spec_file} is not inside an `object X extends Properties(\"...\")`",
                    b.name
                )
            })?;
        let names: Vec<String> = prop
            .captures_iter(&b.text)
            .map(|c| format!("{name}.{}", &c[1]))
            .collect();
        if names.is_empty() {
            return Err(format!(
                "property \"{}\" in {spec_file} declares no `property(\"...\")`",
                b.name
            ));
        }
        if !used.contains(object) {
            used.push(object.clone());
        }
        groups.push(names);
    }
    // The report gives names only, so two properties may not share one.
    let mut all: Vec<&String> = groups.iter().flatten().collect();
    let total = all.len();
    all.sort();
    all.dedup();
    if all.len() != total {
        return Err(format!(
            "{spec_file} has two properties with the same ScalaCheck name; give each its own"
        ));
    }
    Ok((used, groups))
}

/// Properties ScalaCheck reports as passed: `+ Pricing.within range: OK, ...`.
fn passed(_ws: &Path, out: &str) -> Vec<String> {
    regex::Regex::new(r"(?m)\+ (.+?): OK, ")
        .expect("regex")
        .captures_iter(out)
        .map(|c| c[1].to_string())
        .collect()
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
        let blocks: Vec<_> = spec
            .properties_of(super::short_name(&function.name))
            .collect();
        let (objects, groups) = targets(&text, spec_file, &blocks)?;
        let package = package_of(&text)
            .map(|p| format!("{p}."))
            .unwrap_or_default();
        let classes: Vec<String> = objects.iter().map(|o| format!("{package}{o}")).collect();
        let mut run = client(&format!("testOnly {}", classes.join(" ")));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_property_runs_in_the_object_around_it() {
        let spec = r#"package shop

object PricingQedSpec extends Properties("Pricing") {
  // qedseal: property clamp "in range"
  property("in range") = forAll { (x: Int) => true }
}

object CodesQedSpec extends Properties("Codes") {
  // qedseal: property norm "is idempotent"
  property("idempotent") = forAll { (x: Int) => true }
}
"#;
        let f = "src/test/scala/shop/PricingQedSpec.scala";
        let parsed = crate::spec::native::parse_native(Lang::Scala, f, spec).unwrap();
        let blocks: Vec<_> = parsed.properties_of("norm").collect();
        let (objects, groups) = targets(spec, f, &blocks).unwrap();
        assert_eq!(objects, vec!["CodesQedSpec"]);
        assert_eq!(groups, vec![vec!["Codes.idempotent".to_string()]]);
        assert_eq!(
            passed(
                Path::new("."),
                "[info] + Codes.idempotent: OK, passed 200 tests.\n[info] ! Codes.x: Falsified"
            ),
            vec!["Codes.idempotent"]
        );
    }
}

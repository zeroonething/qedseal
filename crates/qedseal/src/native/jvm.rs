//! Java and Kotlin, on Maven or Gradle: the build tool's compile and the
//! linters the build configures (Checkstyle, SpotBugs, detekt, ktlint), the
//! project's tests, jqwik properties (QEDseal writes the run's seed and run
//! count into each `@Property` of the workspace copy), and a T5 harness against
//! Dafny's Java translation.

use super::inputs::{Arg, HarnessRun, cases};
use super::{Cx, Model, Ran, Run, Toolchain, runs_for_t5, short_name, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::{NativeSpec, T5};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;

pub struct Jvm {
    lang: Lang,
}

pub const JAVA: Jvm = Jvm { lang: Lang::Java };
pub const KOTLIN: Jvm = Jvm { lang: Lang::Kotlin };

enum Build {
    Maven,
    Gradle(String),
}

fn build_of(root: &Path) -> Build {
    if root.join("pom.xml").exists() {
        Build::Maven
    } else if root.join("gradlew").exists() {
        Build::Gradle("./gradlew".into())
    } else {
        Build::Gradle("gradle".into())
    }
}

fn build_text(root: &Path) -> String {
    ["pom.xml", "build.gradle", "build.gradle.kts"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(root.join(f)).ok())
        .collect::<Vec<_>>()
        .join("\n")
}

fn gradle(cmd: &str, args: &[&str]) -> Run {
    let mut argv = vec![cmd.to_string(), "-q".into(), "--console=plain".into()];
    argv.extend(args.iter().map(|s| s.to_string()));
    Run::argv(argv)
}

fn maven(args: &[&str]) -> Run {
    let mut argv = sv(&["mvn", "-q", "-B"]);
    argv.extend(args.iter().map(|s| s.to_string()));
    Run::argv(argv)
}

/// `package shop;` / `package shop` in a source file.
pub fn package_of(source: &str) -> Option<String> {
    let re = Regex::new(r"(?m)^\s*package\s+([\w.]+)\s*;?").expect("regex");
    re.captures(source).map(|c| c[1].to_string())
}

/// Rewrite every `@Property(...)` so it runs with this seed and run count.
pub fn pin_properties(spec: &str, seed: u64, runs: u32) -> String {
    let head = Regex::new(r"@Property\b").expect("regex");
    super::rewrite_annotations(spec, &head, |_, args| {
        let mut out = vec![format!("seed = \"{seed}\""), format!("tries = {runs}")];
        out.extend(
            args.iter()
                .filter(|a| {
                    !matches!(
                        a.split('=').next().unwrap_or("").trim(),
                        "seed" | "tries" | "afterFailure"
                    )
                })
                .cloned(),
        );
        format!("@Property({})", out.join(", "))
    })
}

/// Tests that ran, by method name, from the JUnit XML reports Surefire and
/// Gradle write (neither says so on a quiet console).
fn junit_passed(ws: &Path, _out: &str) -> Vec<String> {
    fn reports(dir: &Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() && depth < 12 {
                reports(&p, depth + 1, out);
            } else if name.starts_with("TEST-") && name.ends_with(".xml") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    reports(ws, 0, &mut files);
    let name = Regex::new(r#"^[^>]*?\bname="(\w+)"#).expect("regex");
    let mut out = Vec::new();
    for f in files {
        let xml = std::fs::read_to_string(f).unwrap_or_default();
        for case in xml.split("<testcase").skip(1) {
            let own = case.split("</testcase>").next().unwrap_or(case);
            // A build can be told to ignore failures and still exit 0.
            if !["<skipped", "<failure", "<error"]
                .iter()
                .any(|t| own.contains(t))
                && let Some(c) = name.captures(case)
            {
                out.push(c[1].to_string());
            }
        }
    }
    out
}

impl Jvm {
    fn test_run(&self, root: &Path, filter: Option<(&str, &[String])>) -> Run {
        match (build_of(root), filter) {
            (Build::Maven, None) => maven(&["test"]),
            (Build::Maven, Some((class, methods))) => {
                let sel = if methods.is_empty() {
                    class.to_string()
                } else {
                    format!("{class}#{}", methods.join("+"))
                };
                maven(&[
                    "test",
                    &format!("-Dtest={sel}"),
                    "-Dsurefire.failIfNoSpecifiedTests=false",
                ])
            }
            (Build::Gradle(g), None) => gradle(&g, &["test"]),
            (Build::Gradle(g), Some((class, methods))) => {
                let mut args = vec!["test".to_string(), "--rerun".to_string()];
                if methods.is_empty() {
                    args.push("--tests".into());
                    args.push(class.to_string());
                }
                for m in methods {
                    args.push("--tests".into());
                    args.push(format!("{class}.{m}"));
                }
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                gradle(&g, &refs)
            }
        }
    }
}

impl Toolchain for Jvm {
    fn lang(&self) -> Lang {
        self.lang
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let found: Vec<String> = [
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ]
        .iter()
        .filter(|f| root.join(f).exists())
        .map(|f| format!("{f} found"))
        .collect();
        (
            !found.is_empty(),
            if found.is_empty() {
                vec!["no pom.xml or build.gradle".into()]
            } else {
                found
            },
            json!({}),
        )
    }

    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        let mut v = vec![("java", sv(&["java", "-version"]))];
        match build_of(&cx.root) {
            Build::Maven => v.push(("maven", sv(&["mvn", "-v"]))),
            Build::Gradle(g) => v.push(("gradle", vec![g, "--version".into()])),
        }
        if self.lang == Lang::Kotlin {
            v.push(("kotlinc", sv(&["kotlinc", "-version"])));
        }
        v
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let build = build_of(&cx.root);
        let compile = match &build {
            Build::Maven => maven(&["-DskipTests", "test-compile"]),
            Build::Gradle(g) => gradle(g, &["testClasses"]),
        };
        let mut out = vec![tool_step(cx, self, Tier::T0, "compile", &compile)];
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
            return out;
        }
        let text = build_text(&cx.root);
        let mut linted = false;
        for (marker, id, maven_goal, gradle_task) in [
            (
                "checkstyle",
                "checkstyle",
                "checkstyle:check",
                "checkstyleMain",
            ),
            ("spotbugs", "spotbugs", "spotbugs:check", "spotbugsMain"),
            ("detekt", "detekt", "detekt:check", "detekt"),
            ("ktlint", "ktlint", "ktlint:check", "ktlintCheck"),
        ] {
            if text.contains(marker) {
                linted = true;
                let run = match &build {
                    Build::Maven => maven(&[maven_goal]),
                    Build::Gradle(g) => gradle(g, &[gradle_task]),
                };
                out.push(tool_step(cx, self, Tier::T0, id, &run));
            }
        }
        if !linted {
            out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no linter configured (Checkstyle, SpotBugs, detekt or ktlint)",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| self.test_run(&cx.root, None))
    }

    fn tests_cover_spec(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        Regex::new(r"(?m)^e: .*\.kts?:").is_ok_and(|re| re.is_match(output))
            || output.contains("Compilation error")
            || output.contains("COMPILATION ERROR")
            || output.contains("Compilation failure")
            || output.contains("Compilation failed")
            || output.contains("compileJava FAILED")
            || output.contains("compileKotlin FAILED")
            || output.contains("compileTestKotlin FAILED")
            || output.contains("compileTestJava FAILED")
    }

    fn properties(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String> {
        let short = short_name(&function.name);
        let blocks: Vec<_> = spec.properties_of(short).collect();
        let text = std::fs::read_to_string(ws.join(spec_file)).map_err(|e| e.to_string())?;
        // The @Property methods of each block, as `Class.method`.
        let groups: Vec<Vec<String>> = super::block_functions(&text, spec_file, &blocks)
            .into_iter()
            .map(|fs| {
                fs.into_iter()
                    .filter(|f| f.text.contains("@Property"))
                    .map(|f| f.name)
                    .collect()
            })
            .collect();
        if groups.iter().any(Vec::is_empty) {
            return Err(format!(
                "a property of {} in {spec_file} declares no @Property method",
                function.name
            ));
        }
        let all: Vec<&String> = groups.iter().flatten().collect();
        let class = all[0]
            .rsplit_once('.')
            .map(|(c, _)| c.replace('.', "$"))
            .unwrap_or_default();
        let methods: Vec<String> = all
            .iter()
            .map(|n| super::short_name(n).to_string())
            .collect();
        let path = ws.join(spec_file);
        std::fs::write(
            &path,
            pin_properties(&text, cx.settings.seed, super::runs_for(cx, spec)),
        )
        .map_err(|e| e.to_string())?;
        let fqn = match package_of(&text) {
            Some(p) => format!("{p}.{class}"),
            None => class,
        };
        let mut run = self.test_run(ws, Some((&fqn, &methods)));
        run.ran = Ran::Names(
            junit_passed,
            groups
                .iter()
                .map(|g| g.iter().map(|n| super::short_name(n).to_string()).collect())
                .collect(),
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
        Some(differential(self, cx, ws, f, t5, model))
    }

    fn install_hint(&self) -> &'static str {
        "Install a JDK (21 or newer) with Maven or Gradle, and add net.jqwik:jqwik as a test dependency"
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        } else if e.path().extension().is_some_and(|x| x == "java") {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

fn java_literal(a: &Arg, ty: &str) -> Result<String, String> {
    let t = ty.trim();
    let list = |v: &[i64], suffix: &str| {
        v.iter()
            .map(|n| format!("{n}{suffix}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(match (a, t) {
        (Arg::Int(n), "long" | "Long") => format!("{n}L"),
        (Arg::Int(n), "BigInteger" | "java.math.BigInteger") => {
            format!("java.math.BigInteger.valueOf({n}L)")
        }
        (Arg::Int(n), "int" | "Integer" | "short" | "Short" | "byte" | "Byte") => {
            format!("({t}) {n}")
        }
        (Arg::Bool(b), "boolean" | "Boolean") => b.to_string(),
        (Arg::Seq(v), "int[]") => format!("new int[]{{{}}}", list(v, "")),
        (Arg::Seq(v), "long[]") => format!("new long[]{{{}}}", list(v, "L")),
        (Arg::Seq(v), "List<Integer>" | "java.util.List<Integer>") => {
            format!("java.util.List.of({})", list(v, ""))
        }
        (Arg::Seq(v), "List<Long>" | "java.util.List<Long>") => {
            format!("java.util.List.of({})", list(v, "L"))
        }
        _ => return Err(format!("QEDseal cannot pass a {} as a Java `{t}`", kind(a))),
    })
}

fn kotlin_literal(a: &Arg, ty: &str) -> Result<String, String> {
    let t = ty.trim();
    let list = |v: &[i64], suffix: &str| {
        v.iter()
            .map(|n| format!("{n}{suffix}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(match (a, t) {
        (Arg::Int(n), "Long") => format!("{n}L"),
        (Arg::Int(n), "Int") => format!("{n}"),
        (Arg::Int(n), "BigInteger" | "java.math.BigInteger") => {
            format!("java.math.BigInteger.valueOf({n}L)")
        }
        (Arg::Bool(b), "Boolean") => b.to_string(),
        (Arg::Seq(v), "IntArray") => format!("intArrayOf({})", list(v, "")),
        (Arg::Seq(v), "LongArray") => format!("longArrayOf({})", list(v, "L")),
        (Arg::Seq(v), "List<Int>") => format!("listOf({})", list(v, "")),
        (Arg::Seq(v), "List<Long>") => format!("listOf({})", list(v, "L")),
        _ => {
            return Err(format!(
                "QEDseal cannot pass a {} as a Kotlin `{t}`",
                kind(a)
            ));
        }
    })
}

fn kind(a: &Arg) -> &'static str {
    match a {
        Arg::Int(_) => "Dafny int",
        Arg::Bool(_) => "Dafny bool",
        Arg::Seq(_) => "Dafny seq<int>",
    }
}

/// The Java translation's argument for the model.
pub fn model_java_literal(a: &Arg) -> String {
    match a {
        Arg::Int(n) => format!("java.math.BigInteger.valueOf({n}L)"),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => format!(
            "dafny.DafnySequence.of(dafny.TypeDescriptor.BIG_INTEGER{})",
            v.iter()
                .map(|n| format!(", java.math.BigInteger.valueOf({n}L)"))
                .collect::<String>()
        ),
    }
}

/// The class a Java or Kotlin function is called through, and its parameter types.
fn target(lang: Lang, ws: &Path, f: &FunctionRef) -> Result<(String, Vec<String>), String> {
    let source = std::fs::read_to_string(ws.join(&f.file)).map_err(|e| e.to_string())?;
    let pkg = package_of(&source)
        .map(|p| format!("{p}."))
        .unwrap_or_default();
    let types = super::param_types(lang, &source, &f.file, &f.name)
        .ok_or_else(|| format!("could not find {} in {}", f.name, f.file))?;
    Ok((format!("{pkg}{}", f.name), types))
}

fn differential(
    tc: &Jvm,
    cx: &Cx,
    ws: &Path,
    f: &FunctionRef,
    t5: &T5,
    model: &Model,
) -> Result<HarnessRun, String> {
    let lang = tc.lang;
    if lang == Lang::Java && !f.name.contains('.') {
        return Err("a Java function lives in a class".into());
    }
    let (call, types) = target(lang, ws, f)?;
    if types.len() != t5.args.len() {
        return Err(format!(
            "{} takes {} parameters but the t5 marker gives {} argument types",
            f.name,
            types.len(),
            t5.args.len()
        ));
    }
    let test_java = ws.join("src/test/java");
    for dir in ["_System", "dafny"] {
        copy_tree(&model.path.join(dir), &test_java.join(dir))
            .map_err(|e| format!("could not place the Dafny runtime: {e}"))?;
    }
    let all = cases(&t5.args, cx.settings.seed, runs_for_t5(cx));
    let out_file = ws.join(".qedseal-differential.txt");
    let out_s = out_file.display().to_string();
    let guard = t5.requires.clone().unwrap_or_else(|| "true".into());
    let mut body = String::new();
    for (i, c) in all.iter().enumerate() {
        let margs: Vec<String> = c.iter().map(model_java_literal).collect();
        let shipped: Vec<String> = (0..c.len()).map(|j| format!("a{j}")).collect();
        let mut decls = Vec::new();
        for (j, (a, ty)) in c.iter().zip(&types).enumerate() {
            decls.push(match lang {
                Lang::Kotlin => format!("val a{j}: {ty} = {}", kotlin_literal(a, ty)?),
                _ => format!("{ty} a{j} = {};", java_literal(a, ty)?),
            });
        }
        body.push_str(&match lang {
            Lang::Kotlin => format!(
                "        run {{\n            {}\n            if (!({guard})) out.append(\"QEDSEAL\\t{i}\\tSKIP\\n\") else try {{\n                out.append(\"QEDSEAL\\t{i}\\tOK\\t\" + qedStr({call}({})) + \"\\t\" + qedStr(_System.__default.{}({})) + \"\\n\")\n            }} catch (e: Throwable) {{ out.append(\"QEDSEAL\\t{i}\\tEXC\\t\" + e + \"\\n\") }}\n        }}\n",
                decls.join("\n            "), shipped.join(", "), model.name, margs.join(", ")
            ),
            _ => format!(
                "        {{\n            {}\n            if (!({guard})) {{ out.append(\"QEDSEAL\\t{i}\\tSKIP\\n\"); }} else {{ try {{\n                out.append(\"QEDSEAL\\t{i}\\tOK\\t\" + qedStr({call}({})) + \"\\t\" + qedStr(_System.__default.{}({})) + \"\\n\");\n            }} catch (Throwable e) {{ out.append(\"QEDSEAL\\t{i}\\tEXC\\t\" + e + \"\\n\"); }} }}\n        }}\n",
                decls.join("\n            "), shipped.join(", "), model.name, margs.join(", ")
            ),
        });
    }
    let (path, text) = match lang {
        Lang::Kotlin => (
            ws.join("src/test/kotlin/qedseal/QedsealDifferentialTest.kt"),
            format!(
                "package qedseal\n\nimport net.jqwik.api.Example\n\nfun qedStr(o: Any?): String = when (o) {{\n    is IntArray -> o.contentToString()\n    is LongArray -> o.contentToString()\n    is Array<*> -> o.contentToString()\n    else -> o.toString()\n}}\n\nclass QedsealDifferentialTest {{\n    @Example\n    fun differential() {{\n        val out = StringBuilder()\n{body}        java.io.File({out_s:?}).writeText(out.toString())\n    }}\n}}\n"
            ),
        ),
        _ => (
            test_java.join("qedseal/QedsealDifferentialTest.java"),
            format!(
                "package qedseal;\n\nimport net.jqwik.api.Example;\n\npublic class QedsealDifferentialTest {{\n    static String qedStr(Object o) {{\n        if (o instanceof int[] a) return java.util.Arrays.toString(a);\n        if (o instanceof long[] a) return java.util.Arrays.toString(a);\n        if (o instanceof Object[] a) return java.util.Arrays.toString(a);\n        return String.valueOf(o);\n    }}\n\n    @Example\n    void differential() throws Exception {{\n        StringBuilder out = new StringBuilder();\n{body}        java.nio.file.Files.writeString(java.nio.file.Path.of({out_s:?}), out.toString());\n    }}\n}}\n"
            ),
        ),
    };
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(HarnessRun {
        run: tc.test_run(ws, Some(("qedseal.QedsealDifferentialTest", &[]))),
        cases: all,
        output: Some(out_file),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kotlin_compile_errors_are_recognised() {
        // What Gradle prints with -q.
        assert!(KOTLIN.compile_error(
            "e: file:///w/src/main/kotlin/shop/Pricing.kt:3:12 Return type mismatch"
        ));
        assert!(KOTLIN.compile_error("> Compilation error. See log for more details"));
        assert!(!KOTLIN.compile_error("PricingTest > clamps FAILED"));
    }

    #[test]
    fn junit_reports_name_what_ran() {
        let dir = tempfile::tempdir().unwrap();
        let reports = dir.path().join("target/surefire-reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(
            reports.join("TEST-shop.PricingQedTest.xml"),
            r#"<testsuite name="shop.PricingQedTest" tests="2">
  <testcase name="withinRange" classname="shop.PricingQedTest" time="0.1"/>
  <testcase name="nearestEnd" classname="shop.PricingQedTest"><skipped/></testcase>
  <testcase name="identity" classname="shop.PricingQedTest"><failure message="x"/></testcase>
</testsuite>"#,
        )
        .unwrap();
        assert_eq!(junit_passed(dir.path(), ""), vec!["withinRange"]);
    }

    #[test]
    fn properties_are_pinned() {
        let src = "@Property(tries = 10, shrinking = ShrinkingMode.OFF)\nboolean a(@ForAll int x) { return true; }\n@Property\nboolean b() { return true; }\nimport net.jqwik.api.Property;";
        let out = pin_properties(src, 7, 300);
        assert!(
            out.contains("@Property(seed = \"7\", tries = 300, shrinking = ShrinkingMode.OFF)"),
            "{out}"
        );
        assert!(
            out.contains("@Property(seed = \"7\", tries = 300)\nboolean b"),
            "{out}"
        );
        assert!(out.contains("import net.jqwik.api.Property;"), "{out}");
    }
}

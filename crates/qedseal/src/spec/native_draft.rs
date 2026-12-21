//! `qedseal spec draft` for the languages built-in adapters serve: a new spec
//! file in the language's test layout, or one more placeholder property in an
//! existing one. The placeholder fails on purpose, so an unfilled draft can
//! never pass T2.

use crate::core::syntax::Lang;
use std::path::Path;

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.split('.').next().unwrap_or(name)
}

/// `../` enough times to climb from `from_file`'s directory to the root.
fn up_from(from_file: &str) -> String {
    "../".repeat(from_file.matches('/').count())
}

fn package_line(root: &Path, source: &str, re: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join(source)).ok()?;
    regex::Regex::new(re)
        .ok()?
        .captures(&text)
        .map(|c| c[1].to_string())
}

/// The placeholder property for `key`, in the spec's language.
pub fn placeholder(lang: Lang, key: &str) -> String {
    let todo = format!("TODO: describe a property of {key}");
    let msg = format!("spec for {key} is not written yet");
    let k = upper_first(key);
    match lang {
        Lang::Go => format!(
            "// qedseal: property {key} \"{todo}\"\nfunc TestQed{k}Todo(t *testing.T) {{\n\tt.Fatal(\"{msg}\")\n}}\n"
        ),
        Lang::Rust => format!(
            "// qedseal: property {key} \"{todo}\"\n#[cfg(test)]\n#[test]\nfn qed_{key}_todo() {{\n    panic!(\"{msg}\");\n}}\n"
        ),
        Lang::Java => format!(
            "    // qedseal: property {key} \"{todo}\"\n    @Property\n    boolean todo{k}() {{\n        throw new AssertionError(\"{msg}\");\n    }}\n"
        ),
        Lang::Kotlin => format!(
            "    // qedseal: property {key} \"{todo}\"\n    @Property\n    fun todo{k}(): Boolean = throw AssertionError(\"{msg}\")\n"
        ),
        Lang::CSharp => format!(
            "    // qedseal: property {key} \"{todo}\"\n    [Property]\n    public bool Todo{k}() => throw new System.Exception(\"{msg}\");\n"
        ),
        Lang::Scala => format!(
            "  // qedseal: property {key} \"{todo}\"\n  property(\"todo {key}\") = org.scalacheck.Prop.falsified :| \"{msg}\"\n"
        ),
        Lang::Elixir => format!(
            "  # qedseal: property {key} \"{todo}\"\n  property \"todo {key}\" do\n    flunk(\"{msg}\")\n  end\n"
        ),
        Lang::Php => format!(
            "// qedseal: property {key} \"{todo}\" args=int(0..100)\nfunction qed_todo_{key}(int $x): bool\n{{\n    return false; // {msg}\n}}\n"
        ),
        Lang::Ruby => format!(
            "# qedseal: property {key} \"{todo}\" args=int(0..100)\ndef qed_todo_{key}(x)\n  false # {msg}\nend\n"
        ),
        Lang::C | Lang::Cpp => format!(
            "// qedseal: property {key} \"{todo}\" args=int(0..100)\nint qed_todo_{key}(int x) {{\n    (void)x;\n    return 0; /* {msg} */\n}}\n"
        ),
        Lang::Swift => format!(
            "// qedseal: property {key} \"{todo}\" args=int(0..100)\nfunc qedTodo{k}(_ x: Int) -> Bool? {{\n    false // {msg}\n}}\n"
        ),
        Lang::Dart => format!(
            "// qedseal: property {key} \"{todo}\" args=int(0..100)\nbool? qedTodo{k}(int x) => false; // {msg}\n"
        ),
        Lang::TypeScript | Lang::Python => String::new(),
    }
}

/// A new spec file for `source` holding the placeholder for `key`.
pub fn new_file(lang: Lang, root: &Path, source: &str, spec_file: &str, key: &str) -> String {
    let head = format!(
        "QEDseal spec for {source}. Replace the placeholder with real properties, then a\nhuman approves this file with `qedseal spec approve {spec_file}`."
    );
    let c = |prefix: &str| {
        head.lines()
            .map(|l| format!("{prefix} {l}\n"))
            .collect::<String>()
    };
    let p = placeholder(lang, key);
    let class = stem(spec_file);
    match lang {
        Lang::Go => {
            let pkg = package_line(root, source, r"(?m)^package\s+(\w+)")
                .unwrap_or_else(|| "main".into());
            format!(
                "{}package {pkg}\n\nimport (\n\t\"testing\"\n\n\t\"pgregory.net/rapid\"\n)\n\nvar _ = rapid.Check\n\n// qedseal: runs=200\n{p}",
                c("//")
            )
        }
        Lang::Rust => format!(
            "{}\n#[allow(unused_imports)]\nuse super::*;\n\n// qedseal: runs=200\n{p}",
            c("//!")
        ),
        Lang::Java => {
            let pkg = package_line(root, source, r"(?m)^\s*package\s+([\w.]+)")
                .map(|p| format!("package {p};\n\n"))
                .unwrap_or_default();
            format!(
                "{pkg}import net.jqwik.api.*;\n\n{}class {class} {{\n    // qedseal: runs=200\n{p}}}\n",
                c("//")
            )
        }
        Lang::Kotlin => {
            let pkg = package_line(root, source, r"(?m)^\s*package\s+([\w.]+)")
                .map(|p| format!("package {p}\n\n"))
                .unwrap_or_default();
            format!(
                "{pkg}import net.jqwik.api.*\n\n{}class {class} {{\n    // qedseal: runs=200\n{p}}}\n",
                c("//")
            )
        }
        Lang::CSharp => {
            let ns = package_line(root, source, r"(?m)^\s*namespace\s+([\w.]+)")
                .unwrap_or_else(|| "Qed".into());
            format!(
                "{}using FsCheck.Xunit;\n\nnamespace {ns}.Tests;\n\npublic class {}Qed\n{{\n    // qedseal: runs=200\n{p}}}\n",
                c("//"),
                stem(source)
            )
        }
        Lang::Scala => {
            let pkg = package_line(root, source, r"(?m)^\s*package\s+([\w.]+)")
                .map(|p| format!("package {p}\n\n"))
                .unwrap_or_default();
            format!(
                "{pkg}import org.scalacheck.{{Properties, Test}}\nimport org.scalacheck.rng.Seed\n\n{}object {class} extends Properties(\"{class}\") {{\n  override def overrideParameters(p: Test.Parameters): Test.Parameters =\n    p.withMinSuccessfulTests(sys.env.get(\"QEDSEAL_NUM_RUNS\").map(_.toInt).getOrElse(100))\n      .withInitialSeed(sys.env.get(\"QEDSEAL_SEED\").map(s => Seed(s.toLong)))\n\n  // qedseal: runs=200\n{p}}}\n",
                c("//")
            )
        }
        Lang::Elixir => {
            let module = package_line(root, source, r"(?m)^\s*defmodule\s+([\w.]+)")
                .unwrap_or_else(|| "Qed".into());
            format!(
                "{}defmodule {module}QedTest do\n  use ExUnit.Case, async: true\n  use ExUnitProperties\n\n  @runs String.to_integer(System.get_env(\"QEDSEAL_NUM_RUNS\", \"100\"))\n\n  # qedseal: runs=200\n{p}end\n",
                c("#")
            )
        }
        Lang::Php => format!(
            "<?php\n\n{}\ndeclare(strict_types=1);\n\n// qedseal: runs=200\n{p}",
            c("//")
        ),
        Lang::Ruby => format!(
            "# frozen_string_literal: true\n\n{}\nrequire_relative \"{}{}\"\n\n# qedseal: runs=200\n{p}",
            c("#"),
            up_from(spec_file),
            source.strip_suffix(".rb").unwrap_or(source)
        ),
        Lang::C | Lang::Cpp => format!("{}\n// qedseal: runs=200\n{p}", c("//")),
        Lang::Swift => {
            let target = source
                .strip_prefix("Sources/")
                .and_then(|r| r.split('/').next())
                .unwrap_or("App");
            format!(
                "{}@testable import {target}\n\n// qedseal: runs=200\n{p}",
                c("//")
            )
        }
        Lang::Dart => format!(
            "{}import '{}{source}';\n\n// qedseal: runs=200\n{p}",
            c("//"),
            up_from(spec_file)
        ),
        Lang::TypeScript | Lang::Python => String::new(),
    }
}

/// Add the placeholder for `key` to an existing spec: before the closing
/// brace or `end` of the spec's class or module, or at the end of the file.
pub fn add_to(lang: Lang, text: &str, key: &str) -> String {
    let p = placeholder(lang, key);
    let closing = match lang {
        Lang::Java | Lang::Kotlin | Lang::CSharp | Lang::Scala => text.rfind('}'),
        Lang::Elixir => text.rfind("end"),
        _ => None,
    };
    match closing {
        Some(at) => format!("{}\n{p}{}", text[..at].trim_end(), &text[at..]),
        None => format!("{}\n\n{p}", text.trim_end()),
    }
}

/// How to opt a function in to T5 in this language's spec.
pub fn t5_hint(lang: Lang, key: &str) -> String {
    format!(
        "a marker `{} qedseal: t5 {key} args=<types> requires=<precondition over a0, a1, ...>`",
        lang.comment()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::native::parse_native;

    #[test]
    fn every_template_parses_and_has_the_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            (Lang::Go, "pkg/clamp.go", "package pkg\n"),
            (Lang::Rust, "src/pricing.rs", ""),
            (
                Lang::Java,
                "src/main/java/shop/Pricing.java",
                "package shop;\n",
            ),
            (
                Lang::Kotlin,
                "src/main/kotlin/shop/Pricing.kt",
                "package shop\n",
            ),
            (Lang::CSharp, "src/Shop/Pricing.cs", "namespace Shop;\n"),
            (
                Lang::Scala,
                "src/main/scala/shop/Pricing.scala",
                "package shop\n",
            ),
            (
                Lang::Elixir,
                "lib/shop/pricing.ex",
                "defmodule Shop.Pricing do\nend\n",
            ),
            (Lang::Php, "src/Pricing.php", "<?php\n"),
            (Lang::Ruby, "lib/shop/pricing.rb", ""),
            (Lang::C, "src/clamp.c", ""),
            (Lang::Cpp, "src/clamp.cpp", ""),
            (Lang::Swift, "Sources/Shop/Pricing.swift", ""),
            (Lang::Dart, "lib/pricing.dart", ""),
        ];
        for (lang, source, src) in cases {
            let p = dir.path().join(source);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, src).unwrap();
            let spec = crate::spec::native::spec_path(lang, source);
            let text = new_file(lang, dir.path(), source, &spec, "clamp");
            let parsed = parse_native(lang, &spec, &text)
                .unwrap_or_else(|e| panic!("{lang:?}: {e:?}\n{text}"));
            assert_eq!(parsed.runs, Some(200), "{lang:?}");
            assert_eq!(parsed.properties_of("clamp").count(), 1, "{lang:?}\n{text}");
            let more = add_to(lang, &text, "discount");
            let parsed = parse_native(lang, &spec, &more).unwrap();
            assert_eq!(
                parsed.properties_of("discount").count(),
                1,
                "{lang:?}\n{more}"
            );
            assert_eq!(parsed.properties_of("clamp").count(), 1, "{lang:?}\n{more}");
        }
    }
}

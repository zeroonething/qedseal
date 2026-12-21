//! PHP (Laravel, Symfony and plain Composer projects): `php -l` and PHPStan or
//! Psalm when configured, PHPUnit or Pest, and QEDseal's own property runner.

use super::runner::{self, render, shown};
use super::{Cx, Run, Toolchain, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::NativeSpec;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Php;

fn php_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(
                name.as_str(),
                "vendor" | "node_modules" | ".git" | "storage" | "var" | "cache" | ".qedseal"
            ) {
                php_files(root, &p, out);
            }
        } else if name.ends_with(".php") && out.len() < 500 {
            out.push(p.strip_prefix(root).unwrap_or(&p).display().to_string());
        }
    }
}

fn bin(cx_root: &Path, tool: &str) -> String {
    let local = cx_root.join("vendor/bin").join(tool);
    if local.exists() {
        format!("vendor/bin/{tool}")
    } else {
        tool.to_string()
    }
}

impl Toolchain for Php {
    fn lang(&self) -> Lang {
        Lang::Php
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let ok = root.join("composer.json").exists();
        (
            ok,
            vec![
                if ok {
                    "composer.json found"
                } else {
                    "no composer.json"
                }
                .into(),
            ],
            json!({}),
        )
    }

    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![
            ("php", sv(&["php", "--version"])),
            (
                "phpunit",
                vec![bin(&cx.root, "phpunit"), "--version".into()],
            ),
        ]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut files = Vec::new();
        php_files(&cx.root, &cx.root, &mut files);
        files.sort();
        let mut out = Vec::new();
        if files.is_empty() {
            out.push(step(Tier::T0, "syntax", Verdict::Skipped, "no PHP files"));
        } else {
            let mut argv = sv(&["php", "-l"]);
            argv.extend(files);
            out.push(tool_step(cx, self, Tier::T0, "syntax", &Run::argv(argv)));
        }
        let has = |f: &str| cx.has(f);
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if has("phpstan.neon") || has("phpstan.neon.dist") || has("phpstan.dist.neon") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "phpstan",
                &Run::argv(vec![
                    bin(&cx.root, "phpstan"),
                    "analyse".into(),
                    "--no-progress".into(),
                    "--no-interaction".into(),
                ]),
            ));
        } else if has("psalm.xml") || has("psalm.xml.dist") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "psalm",
                &Run::argv(vec![bin(&cx.root, "psalm"), "--no-progress".into()]),
            ));
        } else {
            out.push(step(
                Tier::T0,
                "types",
                Verdict::Skipped,
                "no PHPStan or Psalm configuration",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        if let Some(t) = cx.cfg_argv("testCommand") {
            return Run::argv(t);
        }
        if cx.has("vendor/bin/pest") {
            Run::new(&["vendor/bin/pest"])
        } else {
            Run::argv(vec![bin(&cx.root, "phpunit")])
        }
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("Parse error") || output.contains("PHP Fatal error:  Uncaught ParseError")
    }

    fn properties(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        function: &FunctionRef,
    ) -> Result<Run, String> {
        let src = std::fs::read_to_string(ws.join(spec_file)).map_err(|e| e.to_string())?;
        let props = runner::props(
            &src,
            spec_file,
            spec,
            &function.name,
            cx.settings.seed,
            super::runs_for(cx, spec),
        )?;
        let int = |n: i64| n.to_string();
        let seq = |v: &[String]| format!("[{}]", v.join(", "));
        let mut body = String::new();
        for (k, p) in props.iter().enumerate() {
            let call = p.callable.replace('.', "::");
            for (i, c) in p.cases.iter().enumerate() {
                let args: Vec<String> = c.iter().map(|a| render(a, seq, int)).collect();
                let s = shown(c);
                body.push_str(&format!(
                    "try {{ qed_check({k}, {i}, '{s}', {call}({})); }} catch (\\Throwable $e) {{ echo \"QEDPROP\\t{k}\\t{i}\\tFAIL\\t{s}: \", get_class($e), ' ', $e->getMessage(), \"\\n\"; exit(1); }}\n",
                    args.join(", ")
                ));
            }
        }
        if ws.join("composer.json").exists() && !ws.join("vendor/autoload.php").exists() {
            return Err("vendor/autoload.php is missing: run composer install".into());
        }
        let autoload = if ws.join("vendor/autoload.php").exists() {
            "require __DIR__ . '/vendor/autoload.php';\n"
        } else {
            ""
        };
        let harness = format!(
            "<?php\n{autoload}require __DIR__ . '/{spec_file}';\n$qed_pass = [];\nfunction qed_check(int $k, int $i, string $a, $r): void {{\n    global $qed_pass;\n    if ($r === null) {{ return; }}\n    if ($r !== true) {{ echo \"QEDPROP\\t$k\\t$i\\tFAIL\\t$a\\n\"; exit(1); }}\n    $qed_pass[$k] = ($qed_pass[$k] ?? 0) + 1;\n}}\n{body}for ($k = 0; $k < {}; $k++) {{ if (($qed_pass[$k] ?? 0) === 0) {{ echo \"QEDPROP\\t$k\\tVACUOUS\\n\"; exit(1); }} }}\n",
            props.len()
        );
        let path: PathBuf = ws.join(".qedseal-props.php");
        std::fs::write(&path, harness).map_err(|e| e.to_string())?;
        Ok(Run::new(&["php", ".qedseal-props.php"]))
    }

    fn install_hint(&self) -> &'static str {
        "Install PHP 8.2+ and Composer, then composer install (PHPUnit or Pest as a dev dependency)"
    }
}

//! Ruby (Rails and plain gems): `ruby -wc`, RuboCop, Sorbet or Steep when
//! configured, RSpec or Minitest, and QEDseal's own property runner.

use super::runner::{self, render, shown};
use super::{Cx, Ran, Run, Toolchain, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::NativeSpec;
use serde_json::{Value, json};
use std::path::Path;

pub struct Ruby;

fn bundled(root: &Path, argv: &[&str]) -> Run {
    if root.join("Gemfile").exists() {
        let mut v = sv(&["bundle", "exec"]);
        v.extend(argv.iter().map(|s| s.to_string()));
        Run::argv(v)
    } else {
        Run::new(argv)
    }
}

fn ruby_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(
                name.as_str(),
                "vendor" | "node_modules" | ".git" | "tmp" | "log" | ".qedseal" | ".bundle"
            ) {
                ruby_files(root, &p, out);
            }
        } else if name.ends_with(".rb") {
            out.push(p.strip_prefix(root).unwrap_or(&p).display().to_string());
        }
    }
}

fn gemfile_has(root: &Path, gem: &str) -> bool {
    ["Gemfile", "Gemfile.lock"]
        .iter()
        .any(|f| std::fs::read_to_string(root.join(f)).is_ok_and(|t| t.contains(gem)))
}

impl Toolchain for Ruby {
    fn lang(&self) -> Lang {
        Lang::Ruby
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let ok = root.join("Gemfile").exists() || root.join("Rakefile").exists();
        (
            ok,
            vec![if ok { "Gemfile found" } else { "no Gemfile" }.into()],
            json!({}),
        )
    }

    fn version_commands(&self, _cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![
            ("ruby", sv(&["ruby", "-v"])),
            ("bundler", sv(&["bundle", "-v"])),
        ]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut files = Vec::new();
        ruby_files(&cx.root, &cx.root, &mut files);
        files.sort();
        let mut out = vec![super::each_file_step(
            cx,
            self,
            "syntax",
            &["ruby", "-wc"],
            &files,
        )];
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if cx.has(".rubocop.yml") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "rubocop",
                &bundled(&cx.root, &["rubocop", "--format", "simple"]),
            ));
        } else if cx.has(".standard.yml") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "standard",
                &bundled(&cx.root, &["standardrb"]),
            ));
        } else {
            out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no RuboCop or Standard configuration",
            ));
        }
        if cx.has("sorbet/config") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "sorbet",
                &bundled(&cx.root, &["srb", "tc"]),
            ));
        } else if cx.has("Steepfile") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "steep",
                &bundled(&cx.root, &["steep", "check"]),
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        if let Some(t) = cx.cfg_argv("testCommand") {
            return Run::argv(t);
        }
        if cx.has("spec") && gemfile_has(&cx.root, "rspec") {
            bundled(&cx.root, &["rspec"])
        } else if cx.has("bin/rails") {
            bundled(&cx.root, &["rails", "test"])
        } else if cx.has("Rakefile") {
            bundled(&cx.root, &["rake", "test"])
        } else {
            bundled(
                &cx.root,
                &[
                    "ruby",
                    "-Ilib",
                    "-Itest",
                    "-e",
                    "Dir['test/**/*_test.rb'].sort.each { |f| require File.expand_path(f) }",
                ],
            )
        }
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("SyntaxError") || output.contains("syntax error")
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
            for (i, c) in p.cases.iter().enumerate() {
                let args: Vec<String> = c.iter().map(|a| render(a, seq, int)).collect();
                let s = shown(c);
                body.push_str(&format!(
                    "begin\n  qed_check({k}, {i}, \"{s}\", {}({}))\nrescue StandardError, ScriptError => e\n  puts \"QEDPROP\\t{k}\\t{i}\\tFAIL\\t{s}: #{{e.class}} #{{e.message}}\"\n  exit 1\nend\n",
                    p.callable,
                    args.join(", ")
                ));
            }
        }
        let done = runner::done_line();
        let harness = format!(
            "$LOAD_PATH.unshift File.expand_path(\"lib\", __dir__)\nrequire_relative \"{spec_file}\"\n$qed_pass = Hash.new(0)\ndef qed_check(k, i, a, r)\n  return if r.nil?\n  unless r == true\n    puts \"QEDPROP\\t#{{k}}\\t#{{i}}\\tFAIL\\t#{{a}}\"\n    exit 1\n  end\n  $qed_pass[k] += 1\nend\n{body}{}.times do |k|\n  if $qed_pass[k].zero?\n    puts \"QEDPROP\\t#{{k}}\\tVACUOUS\"\n    exit 1\n  end\nend\nputs \"{done}\"\n",
            props.len()
        );
        std::fs::write(ws.join(".qedseal-props.rb"), harness).map_err(|e| e.to_string())?;
        let mut run = bundled(ws, &["ruby", ".qedseal-props.rb"]);
        run.ran = Ran::Marker(done);
        Ok(run)
    }

    fn install_hint(&self) -> &'static str {
        "Install Ruby 3.1+ with Bundler, then bundle install"
    }
}

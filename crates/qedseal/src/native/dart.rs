//! Dart and Flutter: `dart analyze` (or `flutter analyze`), `dart test` (or
//! `flutter test`), and QEDseal's property runner as a test file placed beside
//! the spec in the workspace copy.

use super::runner::{self, render, shown};
use super::{Cx, Ran, Run, Toolchain, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier};
use crate::spec::native::NativeSpec;
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;

pub struct Dart;

fn flutter(root: &Path) -> bool {
    std::fs::read_to_string(root.join("pubspec.yaml")).is_ok_and(|t| t.contains("sdk: flutter"))
}

fn tool(root: &Path) -> &'static str {
    if flutter(root) { "flutter" } else { "dart" }
}

impl Toolchain for Dart {
    fn lang(&self) -> Lang {
        Lang::Dart
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let ok = root.join("pubspec.yaml").exists();
        let mut reasons = vec![
            if ok {
                "pubspec.yaml found"
            } else {
                "no pubspec.yaml"
            }
            .to_string(),
        ];
        if ok && flutter(root) {
            reasons.push("Flutter project".into());
        }
        (ok, reasons, json!({}))
    }

    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![("dart", sv(&[tool(&cx.root), "--version"]))]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let lint = cx
            .cfg_argv("lintCommand")
            .map(Run::argv)
            .unwrap_or_else(|| Run::new(&[tool(&cx.root), "analyze"]));
        vec![tool_step(cx, self, Tier::T0, "analyze", &lint)]
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| Run::new(&[tool(&cx.root), "test"]))
    }

    fn tests_cover_spec(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        Regex::new(r"\.dart:\d+:\d+: Error:").is_ok_and(|r| r.is_match(output))
            || output.contains("Failed to load")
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
        let seq = |v: &[String]| format!("<int>[{}]", v.join(", "));
        let mut body = String::new();
        for (k, p) in props.iter().enumerate() {
            for (i, c) in p.cases.iter().enumerate() {
                let args: Vec<String> = c.iter().map(|a| render(a, seq, int)).collect();
                body.push_str(&format!(
                    "    check({k}, {i}, '{}', () => qed.{}({}));\n",
                    shown(c),
                    p.callable,
                    args.join(", ")
                ));
            }
        }
        let (dir, name) = spec_file.rsplit_once('/').unwrap_or(("", spec_file));
        let done = runner::done_line();
        let harness = format!(
            "import 'package:test/test.dart';\nimport '{name}' as qed;\n\nvoid main() {{\n  test('qedseal properties', () {{\n    final passed = <int, int>{{}};\n    void check(int k, int i, String a, bool? Function() f) {{\n      bool? r;\n      try {{\n        r = f();\n      }} catch (e) {{\n        print('QEDPROP\\t$k\\t$i\\tFAIL\\t$a: $e');\n        fail('property $k threw on input ($a)');\n      }}\n      if (r == null) return;\n      if (!r) {{\n        print('QEDPROP\\t$k\\t$i\\tFAIL\\t$a');\n        fail('property $k failed on input ($a)');\n      }}\n      passed[k] = (passed[k] ?? 0) + 1;\n    }}\n{body}    for (var k = 0; k < {n}; k++) {{\n      if ((passed[k] ?? 0) == 0) {{\n        print('QEDPROP\\t$k\\tVACUOUS');\n        fail('property $k never ran');\n      }}\n    }}\n    print('{done}');\n  }});\n}}\n",
            n = props.len()
        );
        let rel = if dir.is_empty() {
            "qedseal_props_test.dart".to_string()
        } else {
            format!("{dir}/qedseal_props_test.dart")
        };
        std::fs::write(ws.join(&rel), harness).map_err(|e| e.to_string())?;
        let mut run = Run::argv(sv(&[tool(ws), "test", &rel]));
        run.ran = Ran::Marker(done);
        Ok(run)
    }

    fn install_hint(&self) -> &'static str {
        "Install the Dart SDK (or Flutter) and add package:test as a dev dependency"
    }
}

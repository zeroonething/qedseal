//! Swift on SwiftPM (Vapor and plain packages): `swift build --build-tests`,
//! SwiftLint when configured, `swift test`, and QEDseal's property runner as a
//! Swift Testing suite placed beside the spec in the workspace copy.

use super::runner::{self, render, shown};
use super::{Cx, Ran, Run, Toolchain, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::NativeSpec;
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;

pub struct Swift;

impl Toolchain for Swift {
    fn lang(&self) -> Lang {
        Lang::Swift
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let ok = root.join("Package.swift").exists();
        (
            ok,
            vec![
                if ok {
                    "Package.swift found"
                } else {
                    "no Package.swift"
                }
                .into(),
            ],
            json!({}),
        )
    }

    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        let mut v = vec![("swift", sv(&["swift", "--version"]))];
        if cx.has(".swiftlint.yml") {
            v.push(("swiftlint", sv(&["swiftlint", "version"])));
        }
        v
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut out = vec![tool_step(
            cx,
            self,
            Tier::T0,
            "build",
            &Run::new(&["swift", "build", "--build-tests"]),
        )];
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if cx.has(".swiftlint.yml") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "swiftlint",
                &Run::new(&["swiftlint", "lint", "--quiet"]),
            ));
        } else {
            out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no .swiftlint.yml",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| Run::new(&["swift", "test"]))
    }

    fn tests_cover_spec(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        Regex::new(r"\.swift:\d+:\d+: error:").is_ok_and(|r| r.is_match(output))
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
                body.push_str(&format!(
                    "        if !qedCheck(passed, {k}, {i}, \"{}\", {}({})) {{ return }}\n",
                    shown(c),
                    p.callable,
                    args.join(", ")
                ));
            }
        }
        let done = runner::done_line();
        let harness = format!(
            "import Testing\n\n@Suite struct QedsealProperties {{\n    final class Passed {{ var counts = [Int: Int]() }}\n\n    private func qedCheck(_ passed: Passed, _ k: Int, _ i: Int, _ a: String, _ r: Bool?) -> Bool {{\n        guard let r = r else {{ return true }}\n        if !r {{\n            print(\"QEDPROP\\t\\(k)\\t\\(i)\\tFAIL\\t\\(a)\")\n            Issue.record(\"property \\(k) failed on input (\\(a))\")\n            return false\n        }}\n        passed.counts[k, default: 0] += 1\n        return true\n    }}\n\n    @Test func qedsealProperties() {{\n        let passed = Passed()\n{body}        for k in 0..<{n} where passed.counts[k, default: 0] == 0 {{\n            print(\"QEDPROP\\t\\(k)\\tVACUOUS\")\n            Issue.record(\"property \\(k) never ran\")\n        }}\n        print(\"{done}\")\n    }}\n}}\n",
            n = props.len()
        );
        let dir = spec_file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        std::fs::write(ws.join(dir).join("QedsealProperties.swift"), harness)
            .map_err(|e| e.to_string())?;
        let mut run = Run::new(&["swift", "test", "--filter", "QedsealProperties"]);
        run.ran = Ran::Marker(done);
        Ok(run)
    }

    fn install_hint(&self) -> &'static str {
        "Install Swift 5.9 or newer from https://swift.org/install"
    }
}

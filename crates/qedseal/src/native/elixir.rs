//! Elixir (Phoenix and plain Mix projects): `mix compile
//! --warnings-as-errors`, Credo when configured, `mix test`, and StreamData
//! properties run with the run's seed (`mix test --seed`) on the property's
//! own lines.

use super::{Cx, Ran, Run, Toolchain, short_name, step, sv, tool_step};
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, StepResult, Tier, Verdict};
use crate::spec::native::NativeSpec;
use serde_json::{Value, json};
use std::path::Path;

pub struct Elixir;

fn mix_has(root: &Path, dep: &str) -> bool {
    std::fs::read_to_string(root.join("mix.exs")).is_ok_and(|t| t.contains(dep))
}

fn mix(args: &[&str]) -> Run {
    let mut r = Run::new(&["mix"]);
    r.argv.extend(args.iter().map(|s| s.to_string()));
    r.env = vec![("MIX_ENV".into(), "test".into())];
    r
}

/// How many properties and tests ExUnit ran: `Result: 3 passed`, or before
/// Elixir 1.20 `3 properties, 2 tests, 0 failures, 2 excluded`.
fn passed(out: &str) -> usize {
    let first = |re: &str| {
        regex::Regex::new(re)
            .expect("regex")
            .captures(out)
            .and_then(|c| c[1].parse::<usize>().ok())
    };
    if let Some(n) = first(r"Result: (\d+) passed") {
        return n;
    }
    let ran = first(r"(\d+) propert(?:y|ies),").unwrap_or(0) + first(r"(\d+) tests?,").unwrap_or(0);
    ran.saturating_sub(first(r"(\d+) excluded").unwrap_or(0))
        .saturating_sub(first(r"(\d+) skipped").unwrap_or(0))
}

impl Toolchain for Elixir {
    fn lang(&self) -> Lang {
        Lang::Elixir
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let ok = root.join("mix.exs").exists();
        (
            ok,
            vec![if ok { "mix.exs found" } else { "no mix.exs" }.into()],
            json!({}),
        )
    }

    fn version_commands(&self, _cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        vec![
            ("elixir", sv(&["elixir", "--short-version"])),
            (
                "erlang",
                sv(&[
                    "erl",
                    "-noshell",
                    "-eval",
                    "io:format(\"~s~n\", [erlang:system_info(otp_release)]), halt().",
                ]),
            ),
        ]
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let mut out = vec![tool_step(
            cx,
            self,
            Tier::T0,
            "compile",
            &mix(&["compile", "--warnings-as-errors", "--force"]),
        )];
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if mix_has(&cx.root, ":credo") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "credo",
                &mix(&["credo", "--strict"]),
            ));
        } else {
            out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no Credo in mix.exs",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        cx.cfg_argv("testCommand")
            .map(Run::argv)
            .unwrap_or_else(|| mix(&["test"]))
    }

    fn tests_cover_spec(&self) -> bool {
        true
    }

    // Mix compares timestamps by the second.
    fn coarse_timestamps(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        output.contains("(CompileError)")
            || output.contains("(SyntaxError)")
            || output.contains("(TokenMissingError)")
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
        let lines: Vec<&str> = src.lines().collect();
        // Each property's `property "..." do` line, run as file:line.
        let mut locations = Vec::new();
        for b in spec.properties_of(short_name(&function.name)) {
            let at = (b.line as usize..b.end_line as usize).find(|i| {
                lines.get(*i).is_some_and(|l| {
                    let t = l.trim_start();
                    t.starts_with("property ") || t.starts_with("test ")
                })
            });
            match at {
                Some(i) => locations.push(format!("{spec_file}:{}", i + 1)),
                None => {
                    return Err(format!(
                        "property \"{}\" in {spec_file} has no `property \"...\" do` after its marker",
                        b.name
                    ));
                }
            }
        }
        let seed = (cx.settings.seed % 1_000_000).to_string();
        let want = locations.len();
        let mut args = vec!["test".to_string()];
        args.extend(locations);
        args.extend(["--seed".to_string(), seed]);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut run = mix(&refs);
        run.ran = Ran::Count(passed, want);
        Ok(run)
    }

    fn install_hint(&self) -> &'static str {
        "Install Elixir and Erlang/OTP, then mix deps.get (StreamData as a test dependency)"
    }
}

#[cfg(test)]
mod tests {
    use super::passed;

    #[test]
    fn executed_counts() {
        assert_eq!(passed("Result: 3 passed (3 properties)"), 3);
        assert_eq!(passed("3 properties, 0 failures"), 3);
        assert_eq!(passed("3 properties, 2 tests, 0 failures, 4 excluded"), 1);
        assert_eq!(passed("nothing here"), 0);
    }
}

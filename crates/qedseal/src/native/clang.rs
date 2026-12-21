//! C and C++ (CMake or Make): the project's build and clang-tidy when
//! configured, CTest (or `make test`), QEDseal's property runner compiled
//! against the function's source, and CBMC proof harnesses as T4 for C.
//!
//! Build output goes to `.qedseal/cache/cmake` (git-ignored by `qedseal
//! init`), never into the project's own build directories.

use super::runner::{self, render, shown};
use super::{Cx, Ran, Run, Toolchain, short_name, step, sv, tool_step};
use crate::core::exec::tail;
use crate::core::syntax::Lang;
use crate::core::types::{FunctionRef, RunCommand, StepResult, Tier, Verdict};
use crate::spec::native::{ArgType, NativeSpec};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;

pub struct Clang {
    lang: Lang,
}

pub const C: Clang = Clang { lang: Lang::C };
pub const CPP: Clang = Clang { lang: Lang::Cpp };

const BUILD_DIR: &str = ".qedseal/cache/cmake";

fn sh(script: &str) -> Run {
    Run::argv(vec!["sh".into(), "-c".into(), script.into()])
}

fn configure() -> String {
    format!(
        "cmake -S . -B {BUILD_DIR} -DCMAKE_BUILD_TYPE=Debug -DCMAKE_EXPORT_COMPILE_COMMANDS=ON >/dev/null"
    )
}

/// Shell-quote one word.
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn include_flags(root: &Path, source: &str) -> String {
    include_dirs(root, source)
        .iter()
        .map(|d| format!("-I{}", q(d)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn include_dirs(root: &Path, source: &str) -> Vec<String> {
    let mut dirs = vec![".".to_string()];
    for d in ["include", "src"] {
        if root.join(d).is_dir() {
            dirs.push(d.into());
        }
    }
    if let Some((d, _)) = source.rsplit_once('/') {
        dirs.push(d.into());
    }
    dirs.dedup();
    dirs
}

impl Clang {
    fn compiler(&self) -> &'static str {
        if self.lang == Lang::Cpp {
            "c++ -std=c++17"
        } else {
            "cc -std=c11"
        }
    }

    fn ext(&self) -> &'static str {
        if self.lang == Lang::Cpp { "cpp" } else { "c" }
    }
}

impl Toolchain for Clang {
    fn lang(&self) -> Lang {
        self.lang
    }

    fn detect(&self, root: &Path) -> (bool, Vec<String>, Value) {
        let found: Vec<String> = ["CMakeLists.txt", "Makefile"]
            .iter()
            .filter(|f| root.join(f).exists())
            .map(|f| format!("{f} found"))
            .collect();
        (
            !found.is_empty(),
            if found.is_empty() {
                vec!["no CMakeLists.txt or Makefile".into()]
            } else {
                found
            },
            json!({}),
        )
    }

    fn version_commands(&self, cx: &Cx) -> Vec<(&'static str, Vec<String>)> {
        let mut v = vec![(
            if self.lang == Lang::Cpp { "c++" } else { "cc" },
            sv(&[
                if self.lang == Lang::Cpp { "c++" } else { "cc" },
                "--version",
            ]),
        )];
        if cx.has("CMakeLists.txt") {
            v.push(("cmake", sv(&["cmake", "--version"])));
        }
        if self.lang == Lang::C {
            v.push(("cbmc", sv(&["cbmc", "--version"])));
        }
        v
    }

    fn t0(&self, cx: &Cx) -> Vec<StepResult> {
        let build = if cx.has("CMakeLists.txt") {
            sh(&format!("{} && cmake --build {BUILD_DIR}", configure()))
        } else {
            Run::new(&["make"])
        };
        let mut out = vec![tool_step(cx, self, Tier::T0, "build", &build)];
        if let Some(lint) = cx.cfg_argv("lintCommand") {
            out.push(tool_step(cx, self, Tier::T0, "lint", &Run::argv(lint)));
        } else if cx.has(".clang-tidy") && cx.has("CMakeLists.txt") {
            out.push(tool_step(
                cx,
                self,
                Tier::T0,
                "clang-tidy",
                &sh(&format!(
                    "find src include -name '*.{}' -o -name '*.h' -o -name '*.hpp' 2>/dev/null | grep -v '\\.qed\\.' | xargs clang-tidy -p {BUILD_DIR} --quiet",
                    self.ext()
                )),
            ));
        } else {
            out.push(step(
                Tier::T0,
                "lint",
                Verdict::Skipped,
                "no .clang-tidy configuration",
            ));
        }
        out
    }

    fn test_command(&self, cx: &Cx) -> Run {
        if let Some(t) = cx.cfg_argv("testCommand") {
            return Run::argv(t);
        }
        if cx.has("CMakeLists.txt") {
            sh(&format!(
                "{} && cmake --build {BUILD_DIR} && ctest --test-dir {BUILD_DIR} --output-on-failure",
                configure()
            ))
        } else {
            Run::new(&["make", "test"])
        }
    }

    fn coarse_timestamps(&self) -> bool {
        true
    }

    fn compile_error(&self, output: &str) -> bool {
        Regex::new(r"\.(c|cc|cpp|cxx|h|hpp):\d+:(\d+:)? (fatal )?error:")
            .is_ok_and(|r| r.is_match(output))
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
        if spec.properties_of(short_name(&function.name)).any(|b| {
            b.args
                .as_ref()
                .is_some_and(|a| a.iter().any(|t| matches!(t, ArgType::SeqInt { .. })))
        }) {
            return Err(
                "the C and C++ runner takes int and bool inputs; seq inputs are not supported"
                    .into(),
            );
        }
        // Prototypes of the property functions, from their definitions.
        let found = crate::scope::functions_in(&src, spec_file).map_err(|e| e.message)?;
        let mut protos = String::new();
        for p in &props {
            let f = found
                .iter()
                .find(|f| f.name == p.callable)
                .ok_or("property function not found")?;
            let header = f.text.split('{').next().unwrap_or("").trim();
            protos.push_str(&format!("{header};\n"));
        }
        let int = |n: i64| format!("{n}LL");
        let seq = |_: &[String]| String::new();
        let mut body = String::new();
        for (k, p) in props.iter().enumerate() {
            for (i, c) in p.cases.iter().enumerate() {
                let args: Vec<String> = c
                    .iter()
                    .map(|a| match a {
                        super::inputs::Arg::Bool(b) => (if *b { "1" } else { "0" }).to_string(),
                        a => render(a, seq, int),
                    })
                    .collect();
                body.push_str(&format!(
                    "    qed_check({k}, {i}, \"{}\", {}({}));\n",
                    shown(c),
                    p.callable,
                    args.join(", ")
                ));
            }
        }
        let done = runner::done_line();
        let harness = format!(
            "#include <stdio.h>\n#include <stdlib.h>\n{protos}static int qed_pass[{n}];\nstatic void qed_check(int k, int i, const char *a, int r) {{\n    if (r < 0) return;\n    if (r == 0) {{ printf(\"QEDPROP\\t%d\\t%d\\tFAIL\\t%s\\n\", k, i, a); exit(1); }}\n    qed_pass[k]++;\n}}\nint main(void) {{\n{body}    for (int k = 0; k < {n}; k++) if (qed_pass[k] == 0) {{ printf(\"QEDPROP\\t%d\\tVACUOUS\\n\", k); return 1; }}\n    printf(\"{done}\\n\");\n    return 0;\n}}\n",
            n = props.len()
        );
        let ext = self.ext();
        std::fs::write(ws.join(format!(".qedseal-props.{ext}")), harness)
            .map_err(|e| e.to_string())?;
        let cc = self.compiler();
        let inc = include_flags(ws, &function.file);
        let out = ".qedseal-props";
        // Helpers in other files come from the project's own static libraries.
        // Exit 126 marks what QEDseal's own compile or link could not do, which
        // says nothing about the code (T0 is what judges the project's build).
        let libs = if ws.join("CMakeLists.txt").exists() {
            format!(
                "( {} && cmake --build {BUILD_DIR} ) >/dev/null 2>&1 || true; libs=$(find {BUILD_DIR} -name '*.a'); ",
                configure()
            )
        } else {
            "libs=$(find . -name '*.a' -not -path './.qedseal/*'); ".to_string()
        };
        let mut run = sh(&format!(
            "{libs}{cc} {inc} -Dmain=qedseal_user_main -c {} -o {out}-src.o || exit 126; {cc} {inc} -c {} -o {out}-spec.o || exit 1; {cc} {inc} -c {out}.{ext} -o {out}-main.o || exit 126; {cc} {out}-src.o {out}-spec.o {out}-main.o $libs $libs -lm -o {out} || exit 126; ./{out}",
            q(&function.file),
            q(spec_file)
        ));
        run.ran = Ran::Marker(done);
        Ok(run)
    }

    fn t4(
        &self,
        cx: &Cx,
        ws: &Path,
        spec_file: &str,
        spec: &NativeSpec,
        f: &FunctionRef,
    ) -> Option<Vec<StepResult>> {
        if self.lang != Lang::C {
            return None;
        }
        let src = std::fs::read_to_string(ws.join(spec_file)).ok()?;
        let found = crate::scope::functions_in(&src, spec_file).unwrap_or_default();
        let proofs: Vec<String> = spec
            .proofs_of(short_name(&f.name))
            .filter_map(|b| {
                found
                    .iter()
                    .find(|g| g.start_line > b.line && g.start_line <= b.end_line.max(b.line + 1))
                    .map(|g| g.name.clone())
            })
            .collect();
        if proofs.is_empty() {
            return Some(vec![step(
                Tier::T4,
                "cbmc",
                Verdict::Refused,
                format!(
                    "{spec_file} opts {} in to T4 but has no `qedseal: proof {}` block with a harness function",
                    f.name,
                    short_name(&f.name)
                ),
            )]);
        }
        let inc: Vec<String> = include_dirs(ws, &f.file)
            .iter()
            .map(|d| format!("-I{d}"))
            .collect();
        let started = std::time::Instant::now();
        // CBMC treats exit() as the end of a path, so code that exits instead
        // of returning would be "proved". Here ending the process is a failure.
        let ends: String = [
            ("exit", "int c", "(void)c; "),
            ("_Exit", "int c", "(void)c; "),
            ("_exit", "int c", "(void)c; "),
            ("quick_exit", "int c", "(void)c; "),
            ("abort", "void", ""),
        ]
        .iter()
        .map(|(f, args, used)| {
            format!(
                "void {f}({args}) {{ {used}__CPROVER_assert(0, \"the code under test calls {f}\"); __CPROVER_assume(0); }}\n"
            )
        })
        .collect();
        let ends_file = ".qedseal-cbmc.c";
        if let Err(e) = std::fs::write(ws.join(ends_file), ends) {
            return Some(vec![step(
                Tier::T4,
                "cbmc",
                Verdict::CouldNotTell,
                e.to_string(),
            )]);
        }
        let mut argv_shown = Vec::new();
        for proof in &proofs {
            let mut argv = sv(&["cbmc", &f.file, spec_file, ends_file, "--function", proof]);
            argv.extend(inc.iter().cloned());
            argv.extend(sv(&[
                "--bounds-check",
                "--pointer-check",
                "--div-by-zero-check",
                "--unwind",
                "16",
                "--unwinding-assertions",
            ]));
            let r = Run::argv(argv.clone()).exec(ws, cx.timeout());
            argv_shown = argv;
            let out = format!("{}\n{}", r.stdout, r.stderr);
            let failed: Vec<&str> = out.lines().filter(|l| l.contains(": FAILURE")).collect();
            let verdict = if r.timed_out || r.spawn_error.is_some() {
                Verdict::CouldNotTell
            } else if out.contains("VERIFICATION SUCCESSFUL")
                && out.contains(&format!("[{proof}.assertion."))
            {
                continue;
            } else if out.contains("VERIFICATION FAILED")
                && !failed.is_empty()
                && failed.iter().all(|l| l.contains("unwinding assertion"))
            {
                Verdict::CouldNotTell
            } else if out.contains("VERIFICATION FAILED") {
                Verdict::Refused
            } else {
                Verdict::CouldNotTell
            };
            let summary = match verdict {
                Verdict::Refused => format!(
                    "CBMC found a failing input for {} in {proof}:\n{}",
                    f.name,
                    failed.join("\n")
                ),
                _ if r.timed_out => format!(
                    "CBMC did not finish within {}s",
                    cx.settings.step_timeout_ms / 1000
                ),
                _ if r.spawn_error.is_some() => format!(
                    "CBMC could not run: {}. Install it from https://github.com/diffblue/cbmc/releases",
                    r.spawn_error.unwrap_or_default()
                ),
                _ if !failed.is_empty() => {
                    format!("CBMC hit its unwinding bound in {proof} before covering every case")
                }
                _ => format!("CBMC gave no verdict for {proof}:\n{}", tail(out.trim(), 8)),
            };
            let mut s = step(Tier::T4, "cbmc", verdict, summary);
            s.command = Some(RunCommand {
                argv: argv_shown,
                cwd: ".".into(),
                timeout_ms: cx.settings.step_timeout_ms,
            });
            s.duration_ms = Some(started.elapsed().as_millis() as u64);
            return Some(vec![s]);
        }
        let mut s = step(
            Tier::T4,
            "cbmc",
            Verdict::Accepted,
            format!(
                "CBMC proved {} harness(es) for {}: {}",
                proofs.len(),
                f.name,
                proofs.join(", ")
            ),
        );
        s.details.insert("harnesses".into(), json!(proofs));
        s.command = Some(RunCommand {
            argv: argv_shown,
            cwd: ".".into(),
            timeout_ms: cx.settings.step_timeout_ms,
        });
        s.duration_ms = Some(started.elapsed().as_millis() as u64);
        Some(vec![s])
    }

    fn install_hint(&self) -> &'static str {
        "Install a C/C++ compiler and CMake (T4 needs CBMC from https://github.com/diffblue/cbmc/releases)"
    }
}

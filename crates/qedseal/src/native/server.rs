//! The protocol loop of a built-in adapter (`qedseal adapter <language>`):
//! newline-delimited JSON requests on stdin, one response per line on stdout.

use super::workspace::Workspace;
use super::{
    Cx, Model, Toolchain, inputs, mutate, runs_for, seed_env, short_name, step, tool_versions,
};
use crate::core::syntax::Lang;
use crate::core::types::{
    FunctionRef, RunCommand, RunSettings, SpecRef, StepResult, Tier, Verdict,
};
use crate::spec::native::{NativeSpec, parse_native};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// Serve the protocol for `lang` until stdin closes or `shutdown` arrives.
pub fn serve(lang: Lang) -> i32 {
    let Some(tc) = super::toolchain(lang) else {
        eprintln!("qedseal adapter: no built-in adapter for {}", lang.id());
        return 2;
    };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        let response = match handle(tc, method, &params) {
            Ok(result) => json!({ "id": id, "result": result }),
            Err((kind, message, next)) => {
                let mut e = json!({ "kind": kind, "message": message });
                if let Some(n) = next {
                    e["next"] = json!(n);
                }
                json!({ "id": id, "error": e })
            }
        };
        let _ = writeln!(stdout, "{response}");
        let _ = stdout.flush();
        if method == "shutdown" {
            break;
        }
    }
    super::workspace::release_cache();
    0
}

type Failure = (&'static str, String, Option<String>);

fn usage(msg: impl Into<String>) -> Failure {
    ("usage", msg.into(), None)
}

fn cx_of(params: &Value) -> Result<Cx, Failure> {
    let root = params
        .get("root")
        .and_then(Value::as_str)
        .ok_or_else(|| usage("params.root is missing"))?;
    let settings: RunSettings = params
        .get("settings")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| usage(format!("params.settings: {e}")))?
        .unwrap_or_default();
    Ok(Cx {
        root: PathBuf::from(root),
        config: params.get("adapterConfig").cloned().unwrap_or(json!({})),
        settings,
    })
}

fn field<T: serde::de::DeserializeOwned>(params: &Value, key: &str) -> Result<T, Failure> {
    serde_json::from_value(params.get(key).cloned().unwrap_or(Value::Null))
        .map_err(|e| usage(format!("params.{key}: {e}")))
}

fn steps(v: Vec<StepResult>) -> Result<Value, Failure> {
    serde_json::to_value(v).map_err(|e| ("internal", e.to_string(), None))
}

fn handle(tc: &dyn Toolchain, method: &str, params: &Value) -> Result<Value, Failure> {
    match method {
        "detect" => {
            let root = params.get("root").and_then(Value::as_str).unwrap_or(".");
            let (supported, reasons, suggested) = tc.detect(std::path::Path::new(root));
            Ok(json!({ "supported": supported, "reasons": reasons, "suggested": suggested }))
        }
        "toolVersions" => {
            let cx = cx_of(params)?;
            serde_json::to_value(tool_versions(tc, &cx))
                .map_err(|e| ("internal", e.to_string(), None))
        }
        "t0" => steps(tc.t0(&cx_of(params)?)),
        "t1" => {
            let cx = cx_of(params)?;
            steps(vec![super::tool_step(
                &cx,
                tc,
                Tier::T1,
                "tests",
                &tc.test_command(&cx),
            )])
        }
        "t2" => {
            let cx = cx_of(params)?;
            steps(t2(
                tc,
                &cx,
                &field(params, "function")?,
                &field(params, "spec")?,
            ))
        }
        "t4" => {
            let cx = cx_of(params)?;
            let f: FunctionRef = field(params, "function")?;
            let s: SpecRef = field(params, "spec")?;
            let (native, ws) = match prepare(&cx, tc, &s) {
                Ok(p) => p,
                Err(st) => return steps(vec![retier(*st, Tier::T4, "t4")]),
            };
            match tc.t4(&cx, ws.path(), &s.file, &native, &f) {
                Some(v) => steps(v),
                None => Err(usage(format!(
                    "unknown method t4 for the {} adapter",
                    tc.lang().id()
                ))),
            }
        }
        "differential" => {
            let cx = cx_of(params)?;
            let f: FunctionRef = field(params, "function")?;
            let s: SpecRef = field(params, "spec")?;
            let m = params.get("model").cloned().unwrap_or(Value::Null);
            let model = Model {
                file: m
                    .get("file")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: m
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                path: PathBuf::from(m.get("path").and_then(Value::as_str).unwrap_or("")),
            };
            steps(vec![differential(tc, &cx, &f, &s, &model)?])
        }
        "shutdown" => Ok(json!({})),
        other => Err(usage(format!("unknown method {other}"))),
    }
}

fn retier(mut s: StepResult, tier: Tier, id: &str) -> StepResult {
    s.tier = tier;
    s.step = id.into();
    s
}

/// Read the spec and copy the repository. Err is the step to report.
fn prepare(
    cx: &Cx,
    tc: &dyn Toolchain,
    spec: &SpecRef,
) -> Result<(NativeSpec, Workspace), Box<StepResult>> {
    let text = std::fs::read_to_string(cx.root.join(&spec.file)).map_err(|e| {
        Box::new(step(
            Tier::T2,
            "properties",
            Verdict::CouldNotTell,
            format!("could not read {}: {e}", spec.file),
        ))
    })?;
    let native = parse_native(tc.lang(), &spec.file, &text).map_err(|e| {
        Box::new(step(
            Tier::T2,
            "properties",
            Verdict::Refused,
            format!("the spec {} is invalid: {}", spec.file, e.message),
        ))
    })?;
    let ws = Workspace::copy(&cx.root).map_err(|e| {
        Box::new(step(
            Tier::T2,
            "properties",
            Verdict::CouldNotTell,
            format!("could not copy the repository to a temporary workspace: {e}"),
        ))
    })?;
    Ok((native, ws))
}

fn t2(tc: &dyn Toolchain, cx: &Cx, function: &FunctionRef, spec: &SpecRef) -> Vec<StepResult> {
    let (native, ws) = match prepare(cx, tc, spec) {
        Ok(p) => p,
        Err(s) => return vec![*s],
    };
    let short = short_name(&function.name);
    let n = native.properties_of(short).count();
    if n == 0 {
        return vec![step(
            Tier::T2,
            "properties",
            Verdict::Refused,
            format!(
                "{} has no `qedseal: property {short} \"...\"` marker",
                spec.file
            ),
        )];
    }
    let runs = runs_for(cx, &native);
    let mut run = match tc.properties(cx, ws.path(), &spec.file, &native, function) {
        Ok(r) => r,
        Err(why) => return vec![step(Tier::T2, "properties", Verdict::CouldNotTell, why)],
    };
    run.env.extend(seed_env(cx.settings.seed, runs));
    let r = run.exec(ws.path(), cx.timeout());
    let mut verdict = super::run_verdict(tc.lang(), &r);
    let incomplete = (verdict == Verdict::Accepted)
        .then(|| run.incomplete(ws.path(), &r))
        .flatten();
    if incomplete.is_some() {
        verdict = Verdict::CouldNotTell;
    }
    let noun = if n == 1 { "property" } else { "properties" };
    let summary = match verdict {
        Verdict::Accepted => format!(
            "{n} approved {noun} of {} passed (seed {}, {runs} runs each)",
            function.name, cx.settings.seed
        ),
        Verdict::Refused => {
            let names: Vec<String> = native
                .properties_of(short)
                .map(|b| b.name.clone())
                .collect();
            match super::runner::describe(&format!("{}\n{}", r.stdout, r.stderr), &names) {
                Some(d) => format!("{d} (seed {})", cx.settings.seed),
                None => format!(
                    "approved {noun} of {} failed (seed {}):\n{}",
                    function.name,
                    cx.settings.seed,
                    super::output_tail(&r, 20)
                ),
            }
        }
        _ if incomplete.is_some() => format!(
            "the properties run {}, so it says nothing about {}",
            incomplete.unwrap_or_default(),
            function.name
        ),
        _ => format!(
            "the properties {}",
            super::unfinished(tc, &r, cx.settings.step_timeout_ms)
        ),
    };
    let mut props = step(Tier::T2, "properties", verdict, summary);
    props.details.insert("seed".into(), json!(cx.settings.seed));
    props.details.insert("numRuns".into(), json!(runs));
    props.details.insert("properties".into(), json!(n));
    props.command = Some(RunCommand {
        argv: run.argv.clone(),
        cwd: run.cwd.clone(),
        timeout_ms: cx.settings.step_timeout_ms,
    });
    props.duration_ms = Some(r.duration_ms);
    let mutation = if verdict == Verdict::Accepted {
        // T2's request allows two step timeouts; mutation gets what the
        // properties left of them.
        let budget = (cx.timeout() * 2)
            .saturating_sub(std::time::Duration::from_millis(r.duration_ms))
            .saturating_sub(std::time::Duration::from_secs(15));
        mutate::run(cx, tc, ws.path(), function, &run, budget)
    } else {
        step(
            Tier::T2,
            "mutation",
            Verdict::Skipped,
            "mutation testing did not run: the properties did not pass",
        )
    };
    tc.ws_finish(ws.path());
    vec![props, mutation]
}

fn differential(
    tc: &dyn Toolchain,
    cx: &Cx,
    f: &FunctionRef,
    s: &SpecRef,
    model: &Model,
) -> Result<StepResult, Failure> {
    let (native, ws) = match prepare(cx, tc, s) {
        Ok(p) => p,
        Err(st) => return Ok(retier(*st, Tier::T3, "differential")),
    };
    let short = short_name(&f.name);
    let Some(t5) = native.t5_of(short) else {
        return Ok(step(
            Tier::T3,
            "differential",
            Verdict::CouldNotTell,
            format!(
                "{} has no `qedseal: t5 {short} args=...` marker giving the argument types",
                s.file
            ),
        ));
    };
    let t5 = t5.clone();
    match tc.differential(cx, ws.path(), f, &t5, model) {
        None => Err(usage(format!(
            "unknown method differential for the {} adapter",
            tc.lang().id()
        ))),
        Some(Err(why)) => Ok(step(Tier::T3, "differential", Verdict::CouldNotTell, why)),
        Some(Ok(h)) => {
            let mut r = h.run.exec(ws.path(), cx.timeout());
            tc.ws_finish(ws.path());
            if let Some(out) = &h.output
                && let Ok(text) = std::fs::read_to_string(out)
            {
                r.stdout = text;
            }
            Ok(inputs::judge(
                &f.name,
                &model.file,
                &h,
                &r,
                cx.settings.seed,
                cx.settings.step_timeout_ms,
            ))
        }
    }
}

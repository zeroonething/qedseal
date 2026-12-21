//! T5: a Dafny model of a function, proven against its contract.
//!
//! A spec opts a function in with `t5`. The model lives beside the source as
//! `<source without extension>.qed.dfy` and declares a top-level function or
//! method with the function's name. The core runs `dafny audit` (any assume,
//! axiom, `{:verify false}`, extern or bodyless lemma refuses the step) and
//! `dafny verify`, then translates the model to the adapter's language so the
//! adapter can differential-test the shipped function against it (a T3 step).
//! The proof covers the model; the differential test is what ties it to the
//! shipped code.

use crate::core::config::{DafnyConfig, STATE_DIR};
use crate::core::exec::{ExecResult, run_process, tail};
use crate::core::syntax::sha256_hex;
use crate::core::types::{Details, RunCommand, StepResult, Tier, Verdict};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub const STEP: &str = "dafny";

/// `src/pricing.ts` -> `src/pricing.qed.dfy`; `src/shop/pricing.py` -> `src/shop/pricing.qed.dfy`.
pub fn model_path_for(source_file: &str) -> String {
    let stem = match source_file.rfind('.') {
        Some(dot) if !source_file[dot..].contains('/') => &source_file[..dot],
        _ => source_file,
    };
    format!("{stem}.qed.dfy")
}

/// A Dafny model that verified and was translated for the adapter.
#[derive(Debug, Clone)]
pub struct Translated {
    /// Repo-relative path of the model.
    pub file: String,
    /// The function or method the adapter compares against.
    pub name: String,
    /// Absolute path of the translation: a `.js` file or a directory holding `module_.py`.
    pub path: PathBuf,
}

fn step(verdict: Verdict, summary: String, details: Details) -> StepResult {
    StepResult {
        tier: Tier::T5,
        step: STEP.into(),
        verdict,
        summary,
        details,
        command: None,
        duration_ms: None,
    }
}

fn argv(cfg: &DafnyConfig, args: &[&str]) -> Vec<String> {
    cfg.command
        .iter()
        .cloned()
        .chain(args.iter().map(|s| s.to_string()))
        .collect()
}

fn not_finished(r: &ExecResult, what: &str) -> Option<String> {
    if let Some(e) = &r.spawn_error {
        return Some(format!(
            "Dafny could not be started ({e}); install Dafny 4.11.0 (see docs/dafny.md) or set `dafny.command` in qedseal.config.json"
        ));
    }
    if r.timed_out {
        return Some(format!("{what} ran out of time"));
    }
    r.exit_code
        .is_none()
        .then(|| format!("{what} was stopped before it finished"))
}

/// The Dafny version, e.g. `4.11.0` (the build hash after `+` is dropped).
pub fn version(root: &Path, cfg: &DafnyConfig) -> Option<String> {
    let r = run_process(
        &argv(cfg, &["--version"]),
        root,
        Duration::from_secs(60),
        &[],
        None,
    );
    (r.exit_code == Some(0)).then(|| {
        let v = r.stdout.trim();
        v.split('+').next().unwrap_or(v).to_string()
    })
}

fn summary_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"Dafny program verifier finished with (\d+) verified, (\d+) errors?(.*)")
            .expect("valid regex")
    })
}

fn first_line_with<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
    text.lines().map(str::trim).find(|l| l.contains(needle))
}

/// What `dafny audit` reported: each finding's line, e.g.
/// `src/pricing.qed.dfy(5,2): Warning: clamp: Definition has `assume` ...`.
fn audit_findings(out: &str) -> Option<Vec<String>> {
    if !out.contains("Dafny auditor completed") {
        return None;
    }
    Some(
        out.lines()
            .map(str::trim)
            .filter(|l| l.contains("Possible mitigation"))
            .map(|l| {
                l.split(" Possible mitigation")
                    .next()
                    .unwrap_or(l)
                    .to_string()
            })
            .collect(),
    )
}

/// Classify `dafny verify` output. Errors refuse; time outs and resource
/// limits are could-not-tell; a clean finish is accepted.
fn verify_verdict(r: &ExecResult) -> (Verdict, String) {
    let out = format!("{}\n{}", r.stdout, r.stderr);
    if let Some(why) = not_finished(r, "dafny verify") {
        return (Verdict::CouldNotTell, why);
    }
    if let Some(c) = summary_line().captures(&out) {
        let verified: u64 = c[1].parse().unwrap_or(0);
        let errors: u64 = c[2].parse().unwrap_or(0);
        let rest = c.get(3).map_or("", |m| m.as_str());
        if errors > 0 {
            let first = first_line_with(&out, "Error").unwrap_or("verification failed");
            return (
                Verdict::Refused,
                format!("Dafny could not prove the model: {errors} error(s); first: {first}"),
            );
        }
        if rest.contains("time out") || rest.contains("out of resource") {
            return (
                Verdict::CouldNotTell,
                format!(
                    "Dafny ran out of time or resources ({}); raise `dafny.timeLimitS` or simplify the proof",
                    rest.trim_start_matches(',').trim()
                ),
            );
        }
        if r.exit_code == Some(0) {
            return (
                Verdict::Accepted,
                format!("Dafny proved the model: {verified} verified, 0 errors"),
            );
        }
    }
    if r.exit_code == Some(2) || r.exit_code == Some(4) {
        let first = first_line_with(&out, "Error").unwrap_or("the model does not resolve");
        return (
            Verdict::Refused,
            format!("Dafny rejected the model: {first}"),
        );
    }
    (
        Verdict::CouldNotTell,
        format!(
            "dafny verify exited {:?} without a result: {}",
            r.exit_code,
            tail(&out, 3)
        ),
    )
}

/// Audit and verify the model. Returns the T5 step.
pub fn prove(
    root: &Path,
    cfg: &DafnyConfig,
    model: &str,
    step_timeout_ms: u64,
    dafny_version: Option<&str>,
) -> StepResult {
    let timeout = Duration::from_millis(step_timeout_ms);
    let mut details = Details::new();
    details.insert("model".into(), model.into());
    let hash = std::fs::read(root.join(model))
        .ok()
        .map(sha256_hex)
        .unwrap_or_default();
    details.insert("modelHash".into(), hash.into());
    details.insert("timeLimitS".into(), cfg.time_limit_s.into());
    if let Some(v) = dafny_version {
        details.insert("dafnyVersion".into(), v.into());
    }
    let started = std::time::Instant::now();

    let audit = run_process(&argv(cfg, &["audit", model]), root, timeout, &[], None);
    if let Some(why) = not_finished(&audit, "dafny audit") {
        return step(Verdict::CouldNotTell, why, details);
    }
    let audit_out = format!("{}\n{}", audit.stdout, audit.stderr);
    if let Some(findings) = audit_findings(&audit_out) {
        details.insert("auditFindings".into(), findings.len().into());
        if let Some(first) = findings.first() {
            let mut s = step(
                Verdict::Refused,
                format!(
                    "the proof is not sound as written: {} audit finding(s) (assume, axiom, {{:verify false}}, extern or a bodyless lemma); first: {first}",
                    findings.len()
                ),
                details,
            );
            s.duration_ms = Some(started.elapsed().as_millis() as u64);
            return s;
        }
    }

    let limit = cfg.time_limit_s.to_string();
    let args = [
        "verify",
        "--allow-warnings",
        "--verification-time-limit",
        limit.as_str(),
        model,
    ];
    let verify = run_process(&argv(cfg, &args), root, timeout, &[], None);
    let (verdict, summary) = verify_verdict(&verify);
    let mut s = step(verdict, summary, details);
    s.command = Some(RunCommand {
        argv: argv(cfg, &args),
        cwd: ".".into(),
        timeout_ms: step_timeout_ms,
    });
    s.duration_ms = Some(started.elapsed().as_millis() as u64);
    s
}

/// The language Dafny translates the model to for an adapter.
fn target_for(adapter: &str) -> Option<&'static str> {
    match adapter {
        "typescript" => Some("js"),
        "python" => Some("py"),
        "go" => Some("go"),
        "java" | "kotlin" | "scala" => Some("java"),
        "csharp" => Some("cs"),
        "rust" => Some("rs"),
        _ => None,
    }
}

/// Translate a verified model for the adapter into `.qedseal/cache/t5/`.
/// Err is a could-not-tell reason.
pub fn translate(
    root: &Path,
    cfg: &DafnyConfig,
    adapter: &str,
    model: &str,
    name: &str,
    step_timeout_ms: u64,
) -> Result<Translated, String> {
    let target = target_for(adapter).ok_or_else(|| {
        format!("Dafny has no translation for the `{adapter}` adapter in QEDseal yet")
    })?;
    let hash = std::fs::read(root.join(model))
        .map(sha256_hex)
        .map_err(|e| format!("could not read {model}: {e}"))?;
    let dir = root
        .join(STATE_DIR)
        .join("cache")
        .join("t5")
        .join(format!("{}-{target}", &hash[..16]));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let out = dir.join("model");
    let out_s = out.display().to_string();
    let mut args = vec![
        "translate",
        target,
        "--no-verify",
        "--include-runtime",
        "--allow-warnings",
    ];
    if target == "rs" {
        // Dafny's Rust backend requires it.
        args.push("--enforce-determinism");
    }
    args.extend(["-o", out_s.as_str(), model]);
    let r = run_process(
        &argv(cfg, &args),
        root,
        Duration::from_millis(step_timeout_ms),
        &[],
        None,
    );
    if let Some(why) = not_finished(&r, "dafny translate") {
        return Err(why);
    }
    let path = match target {
        "js" => dir.join("model.js"),
        "go" => dir.join("model-go").join("src"),
        "java" => dir.join("model-java"),
        "cs" => dir.join("model.cs"),
        "rs" => dir.join("model-rust"),
        _ => dir.join("model-py"),
    };
    if r.exit_code != Some(0) || !path.exists() {
        return Err(format!(
            "dafny translate {target} failed: {}",
            tail(&format!("{}\n{}", r.stdout, r.stderr), 3)
        ));
    }
    Ok(Translated {
        file: model.to_string(),
        name: name.to_string(),
        path,
    })
}

// ---------------------------------------------------------------------------
// Weakening: proof escapes added to a model between base and head.
// ---------------------------------------------------------------------------

/// Dafny source without comments, so a commented-out `assume` is not counted.
fn strip_comments(src: &str) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r"(?s)/\*.*?\*/|//[^\n]*").expect("valid regex"));
    re.replace_all(src, |c: &regex::Captures<'_>| {
        // Keep newlines so line numbers survive.
        c[0].chars().filter(|ch| *ch == '\n').collect::<String>()
    })
    .into_owned()
}

/// Constructs that make a Dafny proof unsound or skip it, with their lines.
pub fn proof_escapes(src: &str) -> Vec<(u32, &'static str)> {
    static R: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let pats = R.get_or_init(|| {
        [
            (r"\bassume\b", "assume"),
            (r"\{\s*:\s*axiom\b", "{:axiom}"),
            (r"\{\s*:\s*verify\s+false\s*\}", "{:verify false}"),
            (r"\{\s*:\s*extern\b", "{:extern}"),
        ]
        .into_iter()
        .map(|(p, n)| (Regex::new(p).expect("valid regex"), n))
        .collect()
    });
    let clean = strip_comments(src);
    let mut out = Vec::new();
    for (i, line) in clean.lines().enumerate() {
        for (re, name) in pats {
            for _ in re.find_iter(line) {
                out.push((i as u32 + 1, *name));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_paths() {
        assert_eq!(model_path_for("src/pricing.ts"), "src/pricing.qed.dfy");
        assert_eq!(
            model_path_for("src/shop/pricing.py"),
            "src/shop/pricing.qed.dfy"
        );
        assert_eq!(model_path_for("lib.d/x"), "lib.d/x.qed.dfy");
    }

    #[test]
    fn escapes_ignore_comments() {
        let src = "// assume false\nmethod m() { assume false; }\n/* {:axiom}\n*/ lemma {:axiom} L()\nfunction {:verify false} f(): int { 1 }\n";
        assert_eq!(
            proof_escapes(src),
            vec![(2, "assume"), (4, "{:axiom}"), (5, "{:verify false}")]
        );
    }

    #[test]
    fn audit_lines() {
        let out = "x.dfy(5,2): Warning: assume statement has no {:axiom} annotation\nx.dfy(5,2): Warning: clamp: Definition has `assume` statement in body. Possible mitigation: Replace.\nDafny auditor completed with 1 findings\n";
        assert_eq!(
            audit_findings(out).unwrap(),
            vec!["x.dfy(5,2): Warning: clamp: Definition has `assume` statement in body."]
        );
        assert_eq!(
            audit_findings("Dafny auditor completed with 0 findings").unwrap(),
            Vec::<String>::new()
        );
        assert!(audit_findings("parse error").is_none());
    }

    fn exec(code: Option<i32>, stdout: &str) -> ExecResult {
        ExecResult {
            exit_code: code,
            stdout: stdout.into(),
            stderr: String::new(),
            timed_out: false,
            spawn_error: None,
            duration_ms: 1,
        }
    }

    #[test]
    fn verify_outcomes() {
        let ok = exec(
            Some(0),
            "\nDafny program verifier finished with 1 verified, 0 errors\n",
        );
        assert_eq!(verify_verdict(&ok).0, Verdict::Accepted);
        let bad = exec(
            Some(4),
            "m.dfy(4,2): Error: a postcondition could not be proved\nDafny program verifier finished with 0 verified, 2 errors\n",
        );
        let (v, s) = verify_verdict(&bad);
        assert_eq!(v, Verdict::Refused);
        assert!(s.contains("m.dfy(4,2): Error"), "{s}");
        let slow = exec(
            Some(4),
            "Dafny program verifier finished with 0 verified, 0 errors, 1 time out\n",
        );
        assert_eq!(verify_verdict(&slow).0, Verdict::CouldNotTell);
        let parse = exec(
            Some(2),
            "m.dfy(1,0): Error: this symbol not expected in Dafny\n1 parse errors detected in m.dfy\n",
        );
        assert_eq!(verify_verdict(&parse).0, Verdict::Refused);
        let mut missing = exec(None, "");
        missing.spawn_error = Some("dafny: not found".into());
        assert_eq!(verify_verdict(&missing).0, Verdict::CouldNotTell);
    }
}

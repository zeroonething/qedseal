//! The assurance ladder: scope the change, look for weakened evidence, run
//! T0 and T1 once, run T2 per function with an approved spec, and combine
//! everything into per-function claims and one verdict.

use super::dafny;
use crate::adapter::AdapterClient;
use crate::core::config::{KeyRole, QedConfig, STATE_DIR, load_config};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::{
    Claim, FunctionRef, RunResult, RunSettings, SpecLabel, SpecRef, StepResult, Tier, ToolVersion,
    Verdict, WeakeningFinding, WeakeningKind,
};
use crate::core::verdict::{claim_verdict, highest_tier, overall_verdict};
use crate::scope::{changed_scope, git};
use crate::spec::approve::load_approvals;
use crate::spec::label::label;
use crate::spec::spec_for_source;
use crate::weaken;
use std::path::{Path, PathBuf};

/// Where the last run is kept for `qedseal receipt` (not committed).
pub const LAST_RUN: &str = "cache/last-run.json";

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub base: Option<String>,
    /// Run against uncommitted changes. Fast feedback; such a run cannot become a receipt.
    pub worktree: bool,
    pub step_timeout_ms: Option<u64>,
    /// Use these settings instead of the config's (verify re-runs with a receipt's settings).
    pub settings: Option<RunSettings>,
}

pub fn last_run_path(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join(LAST_RUN)
}

fn adapter_failure_step(tier: Tier, err: &QedError) -> StepResult {
    StepResult {
        tier,
        step: "adapter".into(),
        verdict: Verdict::CouldNotTell,
        summary: format!(
            "{} (could not tell: the adapter did not finish)",
            err.message
        ),
        details: Default::default(),
        command: None,
        duration_ms: None,
    }
}

fn skipped_t2(summary: String) -> StepResult {
    StepResult {
        tier: Tier::T2,
        step: "properties".into(),
        verdict: Verdict::Skipped,
        summary,
        details: Default::default(),
        command: None,
        duration_ms: None,
    }
}

/// The T4 check for a function whose approved spec opts in. It runs only once
/// T2 passed, since the climb could not reach T4 otherwise.
fn t4_steps(
    a: &mut AdapterClient,
    settings: &RunSettings,
    f: &FunctionRef,
    s: &SpecRef,
    steps: &mut Vec<StepResult>,
) {
    let skipped = |summary: String| StepResult {
        tier: Tier::T4,
        step: "t4".into(),
        verdict: Verdict::Skipped,
        summary,
        details: Default::default(),
        command: None,
        duration_ms: None,
    };
    if highest_tier(steps) != Some(Tier::T2) {
        steps.push(skipped(
            "T4 did not run: a lower tier did not pass".to_string(),
        ));
        return;
    }
    match a.t4(settings, f, s) {
        Ok(Some(mut t4)) => steps.append(&mut t4),
        Ok(None) => steps.push(skipped(format!(
            "the spec in {} opts in to T4, but this adapter has no T4 check",
            s.file
        ))),
        Err(e) => steps.push(adapter_failure_step(Tier::T4, &e)),
    }
}

/// T5 for a function whose approved spec opts in: prove its Dafny model, then
/// differential-test the shipped function against the translated model (T3).
/// It runs only once every lower check passed, and only when a human approved
/// the model too.
#[allow(clippy::too_many_arguments)]
fn t5_steps(
    a: &mut AdapterClient,
    root: &Path,
    config: &QedConfig,
    approvals: &crate::spec::approve::Approvals,
    settings: &RunSettings,
    f: &FunctionRef,
    s: &SpecRef,
    steps: &mut Vec<StepResult>,
) {
    let t5 = |verdict: Verdict, summary: String| StepResult {
        tier: Tier::T5,
        step: dafny::STEP.into(),
        verdict,
        summary,
        details: Default::default(),
        command: None,
        duration_ms: None,
    };
    let reached = highest_tier(steps);
    let below_passed = reached.is_some_and(|t| t >= Tier::T2)
        && steps
            .iter()
            .all(|st| matches!(st.verdict, Verdict::Accepted | Verdict::Skipped));
    if !below_passed {
        steps.push(t5(
            Verdict::Skipped,
            "T5 did not run: a lower tier did not pass".to_string(),
        ));
        return;
    }
    let model = dafny::model_path_for(&f.file);
    let Ok(text) = std::fs::read(root.join(&model)) else {
        steps.push(t5(
            Verdict::Refused,
            format!(
                "the spec in {} opts {} in to T5, but there is no model {model}: write it, or `qedseal spec draft --function {} --t5`",
                s.file,
                f.name,
                f.name
            ),
        ));
        return;
    };
    let hash = crate::core::syntax::sha256_hex(text);
    let model_label = label(config, approvals, &model, Some(&hash));
    if model_label < SpecLabel::S2 {
        steps.push(t5(
            Verdict::Skipped,
            format!(
                "the model {model} is not approved ({model_label}): ask a human to run `qedseal spec approve {model}`"
            ),
        ));
        return;
    }
    let cfg = config.dafny();
    let version = dafny::version(root, &cfg);
    let proof = dafny::prove(
        root,
        &cfg,
        &model,
        settings.step_timeout_ms,
        version.as_deref(),
    );
    if proof.verdict != Verdict::Accepted {
        steps.push(proof);
        return;
    }
    // The differential step (T3) is listed before the proof (T5) it relies on.
    let differential = |verdict: Verdict, summary: String| StepResult {
        tier: Tier::T3,
        step: "differential".into(),
        verdict,
        summary,
        details: Default::default(),
        command: None,
        duration_ms: None,
    };
    let translated = match dafny::translate(
        root,
        &cfg,
        &config.adapter.id,
        &model,
        spec_key(&f.name),
        settings.step_timeout_ms,
    ) {
        Ok(t) => t,
        Err(why) => {
            steps.push(differential(Verdict::CouldNotTell, why));
            steps.push(proof);
            return;
        }
    };
    match a.differential(settings, f, s, &translated) {
        Ok(Some(mut d)) => steps.append(&mut d),
        Ok(None) => steps.push(differential(
            Verdict::Skipped,
            "this adapter has no differential check, so nothing ties the proven model to the shipped function".to_string(),
        )),
        Err(e) => steps.push(adapter_failure_step(Tier::T3, &e)),
    }
    steps.push(proof);
}

/// Spec entry key for a function: the method name for `Class.method`.
fn spec_key(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// Changes to qedseal.config.json that weaken checks.
pub fn config_weakenings(base: Option<&QedConfig>, head: &QedConfig) -> Vec<WeakeningFinding> {
    let Some(base) = base else { return Vec::new() };
    let mut out = Vec::new();
    let mut add = |message: String| {
        out.push(WeakeningFinding {
            kind: WeakeningKind::ConfigWeakened,
            file: "qedseal.config.json".into(),
            line: 1,
            message,
        })
    };
    for k in head.trusted(KeyRole::Approval) {
        if !base
            .trusted(KeyRole::Approval)
            .any(|b| b.keyid == k.keyid && b.public_key_pem == k.public_key_pem)
        {
            add(format!(
                "a new approval key {} is trusted; only a human should add approval keys",
                k.keyid
            ));
        }
    }
    if head.settings.mutation_threshold < base.settings.mutation_threshold {
        add(format!(
            "mutation threshold lowered from {} to {}",
            base.settings.mutation_threshold, head.settings.mutation_threshold
        ));
    }
    if head.settings.num_runs < base.settings.num_runs {
        add(format!(
            "property run count lowered from {} to {}",
            base.settings.num_runs, head.settings.num_runs
        ));
    }
    let (bd, hd) = (base.dafny(), head.dafny());
    if hd.command != bd.command {
        add(format!(
            "Dafny command changed from `{}` to `{}`",
            bd.command.join(" "),
            hd.command.join(" ")
        ));
    }
    if hd.time_limit_s < bd.time_limit_s {
        add(format!(
            "Dafny time limit lowered from {}s to {}s",
            bd.time_limit_s, hd.time_limit_s
        ));
    }
    if head.adapter.command != base.adapter.command {
        add(format!(
            "adapter command changed from `{}` to `{}`",
            base.adapter.command.join(" "),
            head.adapter.command.join(" ")
        ));
    }
    out
}

fn base_config(root: &Path, base: &str) -> Option<QedConfig> {
    let text = git::show(root, base, crate::core::config::CONFIG_FILE).ok()??;
    serde_json::from_str(&text).ok()
}

/// Mutation scores recorded in a receipt for the base commit, if one is in the tree.
fn base_mutation_scores(root: &Path, base: &str) -> Vec<(String, String, f64)> {
    let path = root
        .join(STATE_DIR)
        .join("receipts")
        .join(format!("{base}.json"));
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_str::<crate::core::types::ReceiptFile>(&text) else {
        return Vec::new();
    };
    let Ok(payload) = crate::crypto::dsse::decode_payload(&file.envelope) else {
        return Vec::new();
    };
    let Ok(st) = serde_json::from_slice::<crate::core::types::InTotoStatement>(&payload) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for c in st.predicate.result.claims {
        for s in c.steps {
            if s.step == "mutation"
                && let Some(score) = s.details.get("mutationScore").and_then(|v| v.as_f64())
            {
                out.push((c.function.file.clone(), c.function.name.clone(), score));
            }
        }
    }
    out
}

fn claim_for(
    adapter: Option<&mut AdapterClient>,
    root: &Path,
    config: &QedConfig,
    settings: &RunSettings,
    f: &FunctionRef,
    shared: &[StepResult],
) -> QedResult<Claim> {
    let approvals = load_approvals(root)?;
    let spec_file = spec_for_source(root, &f.file);
    let mut steps: Vec<StepResult> = shared.to_vec();
    let spec = match spec_file {
        Ok(Some(s)) => s.functions.get(spec_key(&f.name)).map(|props| SpecRef {
            file: s.file.clone(),
            hash: s.hash.clone(),
            label: label(config, &approvals, &s.file, Some(&s.hash)),
            properties: props.iter().map(|p| p.name.clone()).collect(),
            t4: s.t4.iter().any(|n| n == spec_key(&f.name)),
            t5: s.t5.iter().any(|n| n == spec_key(&f.name)),
        }),
        Ok(None) => None,
        Err(e) => {
            steps.push(StepResult {
                tier: Tier::T2,
                step: "properties".into(),
                verdict: Verdict::Refused,
                summary: format!("the spec file could not be read: {e}"),
                details: Default::default(),
                command: None,
                duration_ms: None,
            });
            None
        }
    };
    let spec_label = spec.as_ref().map_or(SpecLabel::S0, |s| s.label);
    if !steps.iter().any(|s| s.tier == Tier::T2) {
        match (&spec, adapter) {
            (None, _) => steps.push(skipped_t2(format!(
                "no spec for {} (S0): draft one with `qedseal spec draft --function {}`",
                f.name, f.name
            ))),
            (Some(s), _) if s.label == SpecLabel::S1 => steps.push(skipped_t2(format!(
                "the spec in {} is not approved (S1): ask a human to run `qedseal spec approve {}`",
                s.file, s.file
            ))),
            (Some(_), None) => steps.push(adapter_failure_step(
                Tier::T2,
                &QedError::new(ErrorKind::AdapterFailed, "the adapter is not running"),
            )),
            (Some(s), Some(a)) => {
                match a.t2(settings, f, s) {
                    Ok(mut t2) => steps.append(&mut t2),
                    Err(e) => steps.push(adapter_failure_step(Tier::T2, &e)),
                }
                if s.t4 {
                    t4_steps(a, settings, f, s, &mut steps);
                }
                if s.t5 {
                    t5_steps(a, root, config, &approvals, settings, f, s, &mut steps);
                }
            }
        }
    }
    Ok(Claim {
        function: f.clone(),
        spec,
        tier: highest_tier(&steps),
        spec_label,
        verdict: claim_verdict(&steps),
        steps,
    })
}

/// Run the ladder for the repository containing `cwd`.
pub fn run_ladder(cwd: &Path, opts: &RunOptions) -> QedResult<RunResult> {
    let root = git::toplevel(cwd)?;
    let config = load_config(&root)?;
    let mut settings = opts.settings.unwrap_or(config.settings);
    if let Some(t) = opts.step_timeout_ms {
        settings.step_timeout_ms = t;
    }
    let base = opts.base.clone().unwrap_or_else(|| config.base_ref.clone());
    if !opts.worktree && git::is_dirty(&root)? {
        return Err(QedError::new(ErrorKind::Usage, "there are uncommitted changes; a receipt describes a commit")
            .next("commit the change and run again, or use `qedseal run --worktree` for a quick check that cannot become a receipt"));
    }
    let scope = changed_scope(&root, &base, "HEAD")?;

    let mut weakenings = weaken::detect(&root, &scope.base, &scope.head, &scope.changed_files)?;
    weakenings.extend(config_weakenings(
        base_config(&root, &scope.base).as_ref(),
        &config,
    ));

    let mut tools = vec![ToolVersion {
        name: "qedseal".into(),
        version: crate::VERSION.into(),
    }];
    let mut claims = Vec::new();
    if !scope.functions.is_empty() || !scope.changed_files.is_empty() {
        match AdapterClient::spawn(&root, &config) {
            Ok(mut adapter) => {
                match adapter.tool_versions() {
                    Ok(mut v) => tools.append(&mut v),
                    Err(e) => tools.push(ToolVersion {
                        name: format!("{} (unknown: {})", config.adapter.id, e.message),
                        version: "unknown".into(),
                    }),
                }
                let mut shared = match adapter.t0(&settings, &scope.changed_files, &scope.functions)
                {
                    Ok(s) => s,
                    Err(e) => vec![adapter_failure_step(Tier::T0, &e)],
                };
                match adapter.t1(&settings, &scope.changed_files, &scope.functions) {
                    Ok(mut s) => shared.append(&mut s),
                    Err(e) => shared.push(adapter_failure_step(Tier::T1, &e)),
                }
                for f in &scope.functions {
                    claims.push(claim_for(
                        Some(&mut adapter),
                        &root,
                        &config,
                        &settings,
                        f,
                        &shared,
                    )?);
                }
                adapter.shutdown();
            }
            Err(e) => {
                let shared = vec![
                    adapter_failure_step(Tier::T0, &e),
                    adapter_failure_step(Tier::T1, &e),
                ];
                for f in &scope.functions {
                    claims.push(claim_for(None, &root, &config, &settings, f, &shared)?);
                }
            }
        }
    }

    if let Some(v) = claims
        .iter()
        .flat_map(|c| &c.steps)
        .filter(|s| s.step == dafny::STEP)
        .find_map(|s| s.details.get("dafnyVersion").and_then(|v| v.as_str()))
    {
        tools.push(ToolVersion {
            name: "dafny".into(),
            version: v.to_string(),
        });
    }
    let base_scores = base_mutation_scores(&root, &scope.base);
    for c in &claims {
        let head_score = c
            .steps
            .iter()
            .find(|s| s.step == "mutation")
            .and_then(|s| s.details.get("mutationScore"))
            .and_then(|v| v.as_f64());
        let base_score = base_scores
            .iter()
            .find(|(file, name, _)| *file == c.function.file && *name == c.function.name)
            .map(|(_, _, s)| *s);
        if let Some(h) = head_score
            && let Some(w) = weaken::mutation_score_lowered(
                &c.function.file,
                c.function.start_line,
                base_score,
                h,
            )
        {
            weakenings.push(w);
        }
    }
    weakenings.sort_by(|a, b| (a.file.as_str(), a.line).cmp(&(b.file.as_str(), b.line)));

    let verdict = overall_verdict(&claims, &weakenings);
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    let result = RunResult {
        adapter: config.adapter.id.clone(),
        base: scope.base,
        head: if opts.worktree {
            format!("{}+worktree", scope.head)
        } else {
            scope.head
        },
        claims,
        weakenings,
        verdict,
        tools,
        settings,
    };
    let path = last_run_path(&root);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&result)? + "\n")?;
    Ok(result)
}

/// One line per claim and finding, for humans.
pub fn render(r: &RunResult) -> String {
    let mut s = String::new();
    if r.claims.is_empty() {
        s.push_str("no changed functions\n");
    }
    for c in &r.claims {
        let tier = c.tier.map_or("--".to_string(), |t| t.to_string());
        s.push_str(&format!(
            "{tier}/{}  {:<15} {} ({}:{}-{})\n",
            c.spec_label,
            c.verdict.to_string(),
            c.function.name,
            c.function.file,
            c.function.start_line,
            c.function.end_line
        ));
        for st in &c.steps {
            s.push_str(&format!(
                "    {} {:<11} {:<15} {}\n",
                st.tier,
                st.step,
                st.verdict.to_string(),
                st.summary.lines().next().unwrap_or("")
            ));
        }
    }
    for w in &r.weakenings {
        s.push_str(&format!(
            "weakened: {}:{} {:?}: {}\n",
            w.file, w.line, w.kind, w.message
        ));
    }
    s.push_str(&format!("verdict: {}", r.verdict));
    if let Some(t) = r.claims.iter().filter_map(|c| c.tier).min() {
        s.push_str(&format!(
            " (every claim reached at least {t}: {})",
            t.meaning()
        ));
    }
    s
}

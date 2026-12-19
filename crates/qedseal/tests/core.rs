use assert_cmd::Command;
use qedseal::core::config::{QedConfig, load_config, save_config};
use qedseal::core::errors::{ErrorKind, QedError};
use qedseal::core::exec::{child_env, run_process, tool_verdict};
use qedseal::core::types::{StepResult, Tier, Verdict, WeakeningFinding, WeakeningKind};
use qedseal::core::verdict::{combine, exit_code_for, highest_tier, overall_verdict};
use std::path::Path;
use std::time::Duration;

fn step(tier: Tier, verdict: Verdict) -> StepResult {
    StepResult {
        tier,
        step: format!("{tier}"),
        verdict,
        summary: String::new(),
        details: Default::default(),
        command: None,
        duration_ms: None,
    }
}

fn sh(script: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), script.into()]
}

#[test]
fn verdict_exit_codes() {
    assert_eq!(exit_code_for(Verdict::Accepted), 0);
    assert_eq!(exit_code_for(Verdict::Refused), 1);
    assert_eq!(exit_code_for(Verdict::CouldNotTell), 3);
}

#[test]
fn refused_beats_unknown_beats_accepted() {
    assert_eq!(
        combine([Verdict::Accepted, Verdict::CouldNotTell]),
        Verdict::CouldNotTell
    );
    assert_eq!(
        combine([Verdict::CouldNotTell, Verdict::Refused]),
        Verdict::Refused
    );
    assert_eq!(
        combine([Verdict::Accepted, Verdict::Skipped]),
        Verdict::Accepted
    );
    assert_eq!(combine([Verdict::Skipped]), Verdict::Skipped);
}

#[test]
fn tiers_climb_only_while_accepted() {
    use Tier::*;
    use Verdict::*;
    assert_eq!(
        highest_tier(&[step(T0, Accepted), step(T1, Accepted), step(T2, Refused)]),
        Some(T1)
    );
    assert_eq!(
        highest_tier(&[
            step(T0, Accepted),
            step(T1, CouldNotTell),
            step(T2, Accepted)
        ]),
        Some(T0)
    );
    assert_eq!(highest_tier(&[step(T0, Refused)]), None);
    assert_eq!(
        highest_tier(&[step(T0, Accepted), step(T1, Accepted), step(T2, Skipped)]),
        Some(T1)
    );
}

#[test]
fn any_weakening_refuses() {
    let w = WeakeningFinding {
        kind: WeakeningKind::TestSkipped,
        file: "a.test.ts".into(),
        line: 1,
        message: String::new(),
    };
    assert_eq!(overall_verdict(&[], &[w]), Verdict::Refused);
}

#[test]
fn timeout_is_could_not_tell() {
    let r = run_process(
        &sh("sleep 30"),
        Path::new("."),
        Duration::from_millis(300),
        &[],
        None,
    );
    assert!(r.timed_out);
    assert_eq!(tool_verdict(&r), Verdict::CouldNotTell);
    assert!(
        r.duration_ms < 10_000,
        "timeout must kill the process group promptly"
    );
}

#[test]
fn timeout_kills_grandchildren_holding_the_pipe() {
    let r = run_process(
        &sh("sleep 30 & sleep 30"),
        Path::new("."),
        Duration::from_millis(300),
        &[],
        None,
    );
    assert_eq!(tool_verdict(&r), Verdict::CouldNotTell);
    assert!(r.duration_ms < 10_000);
}

#[test]
fn crash_is_could_not_tell() {
    let r = run_process(
        &sh("kill -9 $$"),
        Path::new("."),
        Duration::from_secs(10),
        &[],
        None,
    );
    assert_eq!(tool_verdict(&r), Verdict::CouldNotTell);
}

#[test]
fn missing_tool_is_could_not_tell() {
    let r = run_process(
        &["qedseal-no-such-tool-xyz".to_string()],
        Path::new("."),
        Duration::from_secs(10),
        &[],
        None,
    );
    assert!(r.spawn_error.is_some());
    assert_eq!(tool_verdict(&r), Verdict::CouldNotTell);
}

#[test]
fn normal_exit_codes() {
    assert_eq!(
        tool_verdict(&run_process(
            &sh("exit 0"),
            Path::new("."),
            Duration::from_secs(10),
            &[],
            None
        )),
        Verdict::Accepted
    );
    assert_eq!(
        tool_verdict(&run_process(
            &sh("exit 1"),
            Path::new("."),
            Duration::from_secs(10),
            &[],
            None
        )),
        Verdict::Refused
    );
}

#[test]
fn secrets_are_not_forwarded() {
    // SAFETY: test-only env mutation; no other test reads these names.
    unsafe {
        std::env::set_var("QEDSEAL_TEST_SECRET", "hunter2");
    }
    let env = child_env(&[]);
    assert!(!env.iter().any(|(k, _)| k == "QEDSEAL_TEST_SECRET"));
    assert!(env.iter().any(|(k, _)| k == "PATH"));
    let r = run_process(
        &sh("echo ${QEDSEAL_TEST_SECRET:-absent}"),
        Path::new("."),
        Duration::from_secs(10),
        &[],
        None,
    );
    assert_eq!(r.stdout.trim(), "absent");
}

#[test]
fn errors_carry_kind_location_and_next() {
    let e = QedError::new(ErrorKind::NotInitialized, "no config")
        .at("x", Some(3))
        .next("qedseal init");
    let v = serde_json::to_value(&e).unwrap();
    assert_eq!(v["kind"], "not-initialized");
    assert_eq!(v["line"], 3);
    assert_eq!(v["next"], "qedseal init");
    assert_eq!(ErrorKind::Usage.exit_code(), 2);
    assert_eq!(ErrorKind::SignatureInvalid.exit_code(), 1);
    assert_eq!(ErrorKind::Internal.exit_code(), 3);
}

#[test]
fn config_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = QedConfig::typescript_default();
    c.base_ref = "develop".into();
    save_config(dir.path(), &c).unwrap();
    let back = load_config(dir.path()).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.settings.mutation_threshold, 80);
    let err = load_config(&dir.path().join("missing")).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotInitialized);
}

#[test]
fn cli_prints_version() {
    Command::cargo_bin("qedseal")
        .unwrap()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicates::str::contains(qedseal::VERSION));
}

#[test]
fn cli_unknown_command_exits_2() {
    Command::cargo_bin("qedseal")
        .unwrap()
        .arg("no-such-command")
        .assert()
        .code(2);
}

#[test]
fn cli_errors_are_json_with_a_kind() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::cargo_bin("qedseal")
        .unwrap()
        .args(["--json", "-C"])
        .arg(dir.path())
        .arg("run")
        .output()
        .unwrap();
    assert_ne!(out.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["error"]["kind"].is_string());
}

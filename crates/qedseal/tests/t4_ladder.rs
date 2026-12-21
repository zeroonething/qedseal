//! The T4 tier: the climb past tiers no adapter offers, how a claim shows
//! them, and the adapter's `t4` method.

use qedseal::adapter::AdapterClient;
use qedseal::core::config::QedConfig;
use qedseal::core::types::{
    FunctionRef, RunSettings, SpecLabel, SpecRef, StepResult, Tier, Verdict,
};
use qedseal::core::verdict::{highest_tier, tiers_not_run};
use std::path::Path;

fn step(tier: Tier, verdict: Verdict) -> StepResult {
    StepResult {
        tier,
        step: format!("{tier}-step"),
        verdict,
        summary: String::new(),
        details: Default::default(),
        command: None,
        duration_ms: None,
    }
}

use Tier::*;
use Verdict::*;

#[test]
fn t4_counts_over_a_t3_no_adapter_offers() {
    let base = [step(T0, Accepted), step(T1, Accepted), step(T2, Accepted)];
    let mut s = base.to_vec();
    s.push(step(T4, Accepted));
    assert_eq!(highest_tier(&s), Some(T4));
    assert_eq!(tiers_not_run(&s, Some(T4)), [T3]);

    let mut refused = base.to_vec();
    refused.push(step(T4, Refused));
    assert_eq!(highest_tier(&refused), Some(T2));
    let mut unknown = base.to_vec();
    unknown.push(step(T4, CouldNotTell));
    assert_eq!(highest_tier(&unknown), Some(T2));
    assert!(tiers_not_run(&unknown, Some(T2)).is_empty());

    // A skipped T4 is not a pass.
    let mut skipped = base.to_vec();
    skipped.push(step(T4, Skipped));
    assert_eq!(highest_tier(&skipped), Some(T2));
}

#[test]
fn a_skipped_step_beside_an_accepted_one_does_not_block() {
    // No linter configured: lint is skipped, the type check passed.
    let s = [
        step(T0, Accepted),
        step(T0, Skipped),
        step(T1, Accepted),
        step(T2, Accepted),
    ];
    assert_eq!(highest_tier(&s), Some(T2));
    let s = [step(T0, Accepted), step(T0, Refused), step(T1, Accepted)];
    assert_eq!(highest_tier(&s), None);
}

#[test]
fn low_tiers_still_stop_the_climb() {
    // T1 with only skipped steps still stops the climb, as in 0.2.0.
    let s = [step(T0, Accepted), step(T1, Skipped), step(T2, Accepted)];
    assert_eq!(highest_tier(&s), Some(T0));
    // So does a T2 with no steps at all.
    let s = [step(T0, Accepted), step(T1, Accepted), step(T4, Accepted)];
    assert_eq!(highest_tier(&s), Some(T1));
}

const FAKE: &str = r#"
import json, sys
mode = sys.argv[1]
for line in sys.stdin:
    req = json.loads(line)
    def reply(body):
        sys.stdout.write(json.dumps({"id": req["id"], **body}) + "\n"); sys.stdout.flush()
    m = req["method"]
    if m == "t4" and mode == "t4":
        assert req["params"]["spec"]["t4"] is True
        reply({"result": [{"tier": "T4", "step": "crosshair", "verdict": "accepted", "summary": "all paths"}]})
    elif m == "shutdown":
        reply({"result": {}}); sys.exit(0)
    else:
        reply({"error": {"kind": "usage", "message": "unknown method: " + m}})
"#;

fn fake(dir: &Path, mode: &str) -> QedConfig {
    std::fs::write(dir.join("fake.py"), FAKE).unwrap();
    let mut c = QedConfig::typescript_default();
    c.adapter.id = "fake".into();
    c.adapter.command = vec!["python3".into(), "fake.py".into(), mode.into()];
    c
}

fn args() -> (RunSettings, FunctionRef, SpecRef) {
    (
        RunSettings::default(),
        FunctionRef {
            file: "src/m.py".into(),
            name: "clamp".into(),
            start_line: 1,
            end_line: 2,
            source_hash: "x".into(),
        },
        SpecRef {
            file: "src/m.qed.py".into(),
            hash: "y".into(),
            label: SpecLabel::S3,
            properties: vec!["p".into()],
            t4: true,
            t5: false,
        },
    )
}

#[test]
fn adapter_t4_returns_steps() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = AdapterClient::spawn(dir.path(), &fake(dir.path(), "t4")).unwrap();
    let (s, f, spec) = args();
    let steps = a.t4(&s, &f, &spec).unwrap().expect("adapter offers t4");
    assert_eq!(steps.len(), 1);
    assert_eq!((steps[0].tier, steps[0].verdict), (T4, Accepted));
    a.shutdown();
}

#[test]
fn an_adapter_without_t4_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = AdapterClient::spawn(dir.path(), &fake(dir.path(), "none")).unwrap();
    let (s, f, spec) = args();
    assert!(a.t4(&s, &f, &spec).unwrap().is_none());
    a.shutdown();
}

#[test]
fn spec_ref_without_t4_serializes_as_before() {
    let (_, _, mut spec) = args();
    spec.t4 = false;
    let v = serde_json::to_value(&spec).unwrap();
    assert!(v.get("t4").is_none(), "{v}");
}

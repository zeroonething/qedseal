use qedseal::core::types::*;
use qedseal::report::to_sarif;

fn result() -> RunResult {
    let f = FunctionRef {
        file: "src/pricing.ts".into(),
        name: "applyDiscount".into(),
        start_line: 3,
        end_line: 9,
        source_hash: "ab".repeat(32),
    };
    let step = |tier, name: &str, verdict| StepResult {
        tier,
        step: name.into(),
        verdict,
        summary: format!("{name} said something"),
        details: Default::default(),
        command: None,
        duration_ms: None,
    };
    RunResult {
        adapter: "typescript".into(),
        base: "a".repeat(40),
        head: "b".repeat(40),
        claims: vec![Claim {
            function: f,
            spec: None,
            tier: Some(Tier::T0),
            spec_label: SpecLabel::S3,
            verdict: Verdict::Refused,
            steps: vec![
                step(Tier::T0, "tsc", Verdict::Accepted),
                step(Tier::T1, "tests", Verdict::Refused),
                step(Tier::T2, "mutation", Verdict::CouldNotTell),
            ],
        }],
        weakenings: vec![
            WeakeningFinding {
                kind: WeakeningKind::TestSkipped,
                file: "src/pricing.test.ts".into(),
                line: 12,
                message: "test 'x' is now skipped".into(),
            },
            WeakeningFinding {
                kind: WeakeningKind::ConfigWeakened,
                file: "qedseal.config.json".into(),
                line: 1,
                message: "threshold lowered".into(),
            },
        ],
        verdict: Verdict::Refused,
        tools: vec![],
        settings: RunSettings::default(),
    }
}

#[test]
fn sarif_validates_against_the_2_1_0_schema() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("data/sarif-2.1.0.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    let log = to_sarif(&result());
    let errors: Vec<String> = validator
        .iter_errors(&log)
        .map(|e| format!("{e} at {}", e.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn sarif_has_one_result_per_problem_with_levels() {
    let log = to_sarif(&result());
    let results = log["runs"][0]["results"].as_array().unwrap();
    assert_eq!(
        results.len(),
        4,
        "refused tests, could-not-tell mutation, two weakenings"
    );
    assert_eq!(results[0]["level"], "error");
    assert_eq!(results[1]["level"], "warning");
    assert!(
        results[0]["message"]["text"]
            .as_str()
            .unwrap()
            .contains("T1/S3")
    );
    assert_eq!(results[2]["ruleId"], "weakening/test-skipped");
    assert_eq!(log["runs"][0]["tool"]["driver"]["name"], "QEDseal");
}

#[test]
fn an_empty_run_is_still_valid_sarif() {
    let mut r = result();
    r.claims.clear();
    r.weakenings.clear();
    let log = to_sarif(&r);
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("data/sarif-2.1.0.schema.json")).unwrap();
    let v = jsonschema::validator_for(&schema).unwrap();
    assert!(v.is_valid(&log));
    // The validator really checks: a wrong version or a bad level fails.
    let mut bad = log.clone();
    bad["version"] = serde_json::json!("9.9.9");
    assert!(!v.is_valid(&bad));
    let mut bad = to_sarif(&result());
    bad["runs"][0]["results"][0]["level"] = serde_json::json!("fatal");
    assert!(!v.is_valid(&bad));
}

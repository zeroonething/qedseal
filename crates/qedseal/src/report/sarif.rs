//! SARIF 2.1.0 output: one result per refused or could-not-tell claim step and
//! per weakening finding, so code scanning tools can show them on the diff.

use crate::core::types::{RunResult, Verdict, WeakeningKind};
use serde_json::{Value, json};

const SCHEMA: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";

fn weakening_rule(kind: WeakeningKind) -> (String, &'static str) {
    let id = serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "weakening".into());
    let text = match kind {
        WeakeningKind::TestFileDeleted => "A test file was deleted.",
        WeakeningKind::TestRemoved => "A test was removed.",
        WeakeningKind::TestSkipped => "A test was skipped.",
        WeakeningKind::AssertionRemoved => "An assertion was removed.",
        WeakeningKind::AssertionLoosened => "An assertion was loosened.",
        WeakeningKind::SpecDeleted => "A spec file was deleted.",
        WeakeningKind::PropertyRemoved => "A spec property was removed.",
        WeakeningKind::PropertyChanged => "A spec property was changed.",
        WeakeningKind::RunCountLowered => "A property run count was lowered.",
        WeakeningKind::TypeEscapeAdded => "A type escape (as any, @ts-ignore) was added.",
        WeakeningKind::LintDisableAdded => "A lint rule was disabled.",
        WeakeningKind::MutationScoreLowered => "The mutation score went down.",
        WeakeningKind::ConfigWeakened => "QEDseal's configuration was weakened.",
        WeakeningKind::ProofEscapeAdded => {
            "An assume, axiom, {:verify false} or extern was added to a Dafny model."
        }
    };
    (format!("weakening/{id}"), text)
}

/// Build a SARIF 2.1.0 log for a run.
pub fn to_sarif(r: &RunResult) -> Value {
    let mut rules: Vec<Value> = Vec::new();
    let rule_index = |id: &str, text: &str, rules: &mut Vec<Value>| -> usize {
        if let Some(i) = rules.iter().position(|r| r["id"] == id) {
            return i;
        }
        rules.push(json!({ "id": id, "shortDescription": { "text": text } }));
        rules.len() - 1
    };
    let mut results = Vec::new();
    for c in &r.claims {
        for s in &c.steps {
            let (level, rule, text) = match s.verdict {
                Verdict::Refused => (
                    "error",
                    format!("claim/{}/{}/refused", s.tier, s.step),
                    "A verification step refused the change.",
                ),
                Verdict::CouldNotTell => (
                    "warning",
                    format!("claim/{}/{}/could-not-tell", s.tier, s.step),
                    "A verification step did not finish, so nothing is known.",
                ),
                _ => continue,
            };
            let idx = rule_index(&rule, text, &mut rules);
            results.push(json!({
                "ruleId": rule,
                "ruleIndex": idx,
                "level": level,
                "message": { "text": format!("{} ({}/{}): {}", c.function.name, s.tier, c.spec_label, s.summary) },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": c.function.file },
                        "region": { "startLine": c.function.start_line.max(1), "endLine": c.function.end_line.max(c.function.start_line).max(1) }
                    }
                }]
            }));
        }
    }
    for w in &r.weakenings {
        let (rule, text) = weakening_rule(w.kind);
        let idx = rule_index(&rule, text, &mut rules);
        results.push(json!({
            "ruleId": rule,
            "ruleIndex": idx,
            "level": "error",
            "message": { "text": w.message },
            "locations": [{
                "physicalLocation": {
                    "artifactLocation": { "uri": w.file },
                    "region": { "startLine": w.line.max(1) }
                }
            }]
        }));
    }
    json!({
        "$schema": SCHEMA,
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "QEDseal",
                    "version": crate::VERSION,
                    "informationUri": "https://github.com/zeroonething/qedseal",
                    "rules": rules
                }
            },
            "versionControlProvenance": [{ "repositoryUri": "file:///", "revisionId": r.head }],
            "results": results
        }]
    })
}

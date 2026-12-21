//! The pull request bundle a fork's unprivileged job leaves behind, and the
//! comment a separate `workflow_run` job renders from it. The bundle is data
//! from a job that ran the pull request's code, so every string in it is
//! escaped and nothing in it is trusted to say which pull request it is for.

use super::markdown::{MARKER, badge_label, badge_url, claims_and_weakenings, code_cell, prose};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::RunResult;
use crate::receipt::contributor::{ContributorReport, ContributorStatus};
use serde::{Deserialize, Serialize};

pub const PR_BUNDLE_SCHEMA: &str = "https://qedseal.dev/pr-bundle/v0";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrBundle {
    pub schema: String,
    /// Pull request number, as the fork's job saw it.
    pub pr: u64,
    /// Head commit of the pull request, as the fork's job saw it.
    pub head_sha: String,
    /// The CI run of the ladder on the pull request head (unsigned).
    pub run: RunResult,
    pub contributor: ContributorReport,
}

/// Read a bundle and check that it is for the pull request and head commit
/// the triggering run says, which the comment job takes from GitHub itself.
pub fn load_bundle(text: &str, pr: u64, head_sha: &str) -> QedResult<PrBundle> {
    let b: PrBundle = serde_json::from_str(text)
        .map_err(|e| QedError::new(ErrorKind::Usage, format!("the bundle cannot be read: {e}")))?;
    if b.schema != PR_BUNDLE_SCHEMA {
        return Err(QedError::new(
            ErrorKind::Usage,
            format!("not a QEDseal pull request bundle (schema {:?})", b.schema),
        ));
    }
    // The run's own head is usually GitHub's merge commit for the pull request,
    // so only the pull request number and head commit are compared.
    if b.pr != pr || !b.head_sha.eq_ignore_ascii_case(head_sha) {
        return Err(QedError::new(
            ErrorKind::Usage,
            format!(
                "refused: the bundle says pull request #{} at {}, but the triggering run is #{pr} at {head_sha}",
                b.pr, b.head_sha
            ),
        ));
    }
    Ok(b)
}

fn contributor_section(c: &ContributorReport) -> String {
    let receipt = c.receipt.as_deref().map(code_cell).unwrap_or_default();
    match c.status {
        ContributorStatus::None => "No contributor receipt was sent with this pull request. A contributor can run `qedseal run` and `qedseal receipt` in their fork and commit the receipt.\n".into(),
        ContributorStatus::Stale => format!(
            "The contributor receipt {receipt} is **stale**: these files changed after its commit, so it was not re-checked: {}.\n",
            c.changed_after.iter().map(|f| code_cell(f)).collect::<Vec<_>>().join(", ")
        ),
        ContributorStatus::Invalid => format!(
            "The contributor receipt {receipt} is **not valid**: {}. Do not rely on it.\n",
            prose(c.problem.as_deref().unwrap_or("unknown problem"))
        ),
        ContributorStatus::Checked => {
            let Some(v) = &c.verify else {
                return "The contributor receipt was checked, but no result was recorded.\n".into();
            };
            let trust = if v.signer_trusted {
                format!("trusted by {}", prose(&v.trusted_by))
            } else {
                "**valid signature, but this repository does not trust the signer** (a contributor)".into()
            };
            let rerun = match v.rerun_verdict {
                Some(r) => format!(
                    "the receipt records **{}**; a clean re-run in CI gave **{r}**, so the receipt is **{}**",
                    v.receipt_verdict, v.verdict
                ),
                None => format!(
                    "the receipt records **{}**; its claims were not re-run",
                    v.receipt_verdict
                ),
            };
            let mut s = format!(
                "Contributor receipt {receipt} for {}: signer {}, {trust}; {rerun}.\n",
                code_cell(&v.commit),
                code_cell(&v.signer)
            );
            for d in &v.differences {
                s.push_str(&format!(
                    "- differs: {} {}: receipt {} / re-run {}\n",
                    code_cell(&d.function),
                    prose(&d.what),
                    prose(&d.receipt),
                    prose(&d.rerun)
                ));
            }
            s
        }
    }
}

/// The comment for a fork pull request.
pub fn fork_markdown(b: &PrBundle) -> String {
    let r = &b.run;
    let label = badge_label(r);
    let mut md = String::new();
    md.push_str(MARKER);
    md.push('\n');
    md.push_str(&format!("![QEDseal: {label}]({})\n\n", badge_url(r)));
    md.push_str(&format!(
        "### QEDseal {}: {label} at {} (pull request from a fork)\n\n",
        r.verdict,
        code_cell(&b.head_sha[..12.min(b.head_sha.len())])
    ));
    md.push_str(&claims_and_weakenings(r));
    md.push_str("#### Contributor receipt\n\n");
    md.push_str(&contributor_section(&b.contributor));
    md.push_str("\n---\n");
    md.push_str(
        "The results above come from this pull request's CI run, which ran without privileges and is not signed: a fork's pull request runs the workflow file from the fork. \
After merge, the default branch's run signs a receipt with this repository's identity. To re-check the contributor's receipt yourself: `qedseal verify --contributor --base <base>` in a checkout of the pull request.\n\n",
    );
    md.push_str(
        "<sub>Tiers: T0 types and lint pass, T1 existing tests pass, T2 approved properties hold and mutation score meets the threshold, T3 the shipped function matched a proven Dafny model on generated inputs, T4 a bounded symbolic check covered every path, T5 Dafny proved the model against its contract. \
Spec labels: S0 no spec, S1 spec not approved by a human, S2 spec reviewed by a human (unsigned), S3 spec approved and signed by a human.</sub>\n",
    );
    md
}

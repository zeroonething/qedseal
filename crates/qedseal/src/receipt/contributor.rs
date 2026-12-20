//! Contributor receipts: a fork pull request may carry a receipt its author
//! signed (`.qedseal/receipts/<commit>.json`). CI finds it, checks that it
//! still describes the pull request (only receipts changed after its commit),
//! and verifies it without trusting the contributor's signer.

use super::verify::{VerifyOptions, VerifyReport, verify_receipt};
use crate::core::errors::QedResult;
use crate::scope::git;
use serde::{Deserialize, Serialize};
use std::path::Path;

const RECEIPTS_PREFIX: &str = ".qedseal/receipts/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContributorStatus {
    /// A current receipt was found and verified (see `verify` for the verdict).
    Checked,
    /// The receipt's commit is followed by changes to other files, so it does
    /// not describe the pull request any more; it was not re-checked.
    Stale,
    /// The pull request carries no receipt.
    None,
    /// A receipt was found but could not be verified (see `problem`).
    Invalid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributorReport {
    pub status: ContributorStatus,
    /// Path of the receipt in the repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<String>,
    /// The commit the receipt describes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// Files other than receipts changed between the receipt's commit and head.
    #[serde(default)]
    pub changed_after: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<VerifyReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

fn commit_of(path: &str) -> Option<String> {
    let name = path.strip_prefix(RECEIPTS_PREFIX)?.strip_suffix(".json")?;
    (name.len() == 40 && name.bytes().all(|b| b.is_ascii_hexdigit())).then(|| name.to_string())
}

/// The receipt added or changed by the pull request (`base...head`) whose
/// commit is the nearest ancestor of head, and the files changed after it.
pub fn find_contributor_receipt(
    root: &Path,
    base: &str,
    head: &str,
) -> QedResult<Option<(String, String, Vec<String>)>> {
    let changed = git::git(
        root,
        &[
            "diff",
            "--name-only",
            "--diff-filter=AM",
            &format!("{base}...{head}"),
            "--",
            RECEIPTS_PREFIX,
        ],
    )?;
    let mut best: Option<(u64, String, String)> = None;
    for path in changed.lines() {
        let Some(commit) = commit_of(path) else {
            continue;
        };
        if git::git(root, &["merge-base", "--is-ancestor", &commit, head]).is_err() {
            continue;
        }
        let distance: u64 = git::git(root, &["rev-list", "--count", &format!("{commit}..{head}")])?
            .trim()
            .parse()
            .unwrap_or(u64::MAX);
        if best.as_ref().is_none_or(|(d, _, _)| distance < *d) {
            best = Some((distance, path.to_string(), commit));
        }
    }
    let Some((_, path, commit)) = best else {
        return Ok(None);
    };
    let after: Vec<String> = git::git(root, &["diff", "--name-only", &commit, head])?
        .lines()
        .filter(|f| !f.starts_with(RECEIPTS_PREFIX))
        .map(str::to_string)
        .collect();
    Ok(Some((path, commit, after)))
}

/// Find and verify the pull request's contributor receipt.
pub fn check_contributor_receipt(
    root: &Path,
    base: &str,
    head: &str,
    opts: &VerifyOptions,
) -> QedResult<ContributorReport> {
    let root = git::toplevel(root)?;
    let mut report = ContributorReport {
        status: ContributorStatus::None,
        receipt: None,
        commit: None,
        changed_after: Vec::new(),
        verify: None,
        problem: None,
    };
    let Some((path, commit, after)) = find_contributor_receipt(&root, base, head)? else {
        return Ok(report);
    };
    report.receipt = Some(path.clone());
    report.commit = Some(commit);
    if !after.is_empty() {
        report.status = ContributorStatus::Stale;
        report.changed_after = after;
        return Ok(report);
    }
    // The receipt as committed at head, not as it may sit in the working tree.
    let text = git::show(&root, head, &path)?.unwrap_or_default();
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("receipt.json");
    std::fs::write(&file, text)?;
    let opts = VerifyOptions {
        contributor: true,
        ..opts.clone()
    };
    match verify_receipt(&root, &file, &opts) {
        Ok(mut v) => {
            v.receipt = path;
            report.status = ContributorStatus::Checked;
            report.verify = Some(v);
        }
        Err(e) => {
            report.status = ContributorStatus::Invalid;
            report.problem = Some(format!("{} ({})", e.message, e.kind.as_str()));
        }
    }
    Ok(report)
}

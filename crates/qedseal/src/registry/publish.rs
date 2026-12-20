//! Write a receipt and the updated index to the receipts branch with git
//! plumbing (a private index file, `commit-tree`, and a compare-and-swap
//! `update-ref`), so the checked-out branch and working tree are never touched.
//! Pushing the branch is the caller's job (`git push origin qedseal-receipts`).

use super::index::{IndexEntry, ReceiptIndex};
use super::{INDEX_FILE, receipt_path_on_branch};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::{IN_TOTO_STATEMENT_TYPE, RECEIPT_PREDICATE_TYPE};
use crate::receipt::{read_receipt, statement_unverified};
use crate::scope::git;
use crate::spec::approve::now_rfc3339;
use serde::Serialize;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The identity on receipts-branch commits; they are bookkeeping, not code.
const COMMITTER_NAME: &str = "QEDseal";
const COMMITTER_EMAIL: &str = "qedseal@users.noreply.github.com";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Published {
    pub branch: String,
    /// The commit the receipt is about.
    pub commit: String,
    /// Path of the receipt on the branch.
    pub path: String,
    /// The new tip of the receipts branch.
    pub branch_commit: String,
    /// How many receipts the index lists now.
    pub receipts: usize,
    pub next: String,
}

fn plumbing(
    root: &Path,
    index_file: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
) -> QedResult<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(root)
        .args(args)
        .env("GIT_INDEX_FILE", index_file)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("GIT_AUTHOR_NAME", COMMITTER_NAME)
        .env("GIT_AUTHOR_EMAIL", COMMITTER_EMAIL)
        .env("GIT_COMMITTER_NAME", COMMITTER_NAME)
        .env("GIT_COMMITTER_EMAIL", COMMITTER_EMAIL)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        QedError::new(ErrorKind::ToolMissing, format!("git: {e}")).next("install git")
    })?;
    if let Some(bytes) = stdin {
        child
            .stdin
            .take()
            .ok_or_else(|| QedError::new(ErrorKind::Internal, "git stdin"))?
            .write_all(bytes)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(QedError::new(
            ErrorKind::Internal,
            format!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Add `receipt_file` to `branch` in the repository containing `cwd`.
pub fn publish_receipt(cwd: &Path, receipt_file: &Path, branch: &str) -> QedResult<Published> {
    let root = git::toplevel(cwd)?;
    let receipt = read_receipt(receipt_file)?;
    let st = statement_unverified(&receipt)?;
    if st.type_ != IN_TOTO_STATEMENT_TYPE || st.predicate_type != RECEIPT_PREDICATE_TYPE {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            "not a QEDseal receipt statement",
        ));
    }
    let commit = st.predicate.result.head.clone();
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("the receipt's head {commit:?} is not a commit id"),
        ));
    }
    let path = receipt_path_on_branch(&commit);
    let now = now_rfc3339();
    let full_ref = format!("refs/heads/{branch}");
    let parent = git::git(&root, &["rev-parse", "--verify", "--quiet", &full_ref])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut index = match &parent {
        Some(p) => match git::show(&root, p, INDEX_FILE)? {
            Some(text) => serde_json::from_str::<ReceiptIndex>(&text).map_err(|e| {
                QedError::new(
                    ErrorKind::ReceiptInvalid,
                    format!("{INDEX_FILE} on {branch} cannot be read: {e}"),
                )
                .next(format!("fix or delete {INDEX_FILE} on the {branch} branch"))
            })?,
            None => ReceiptIndex::empty(&now),
        },
        None => ReceiptIndex::empty(&now),
    };
    index.insert(IndexEntry::from_receipt(&receipt, &st, path.clone()), &now);
    let mut index_json = serde_json::to_string_pretty(&index)?;
    index_json.push('\n');

    // A file of git's own, removed with the directory.
    let tmp = tempfile::tempdir()?;
    let idx = tmp.path().join("index");
    let receipt_bytes = std::fs::read(receipt_file)?;
    let receipt_blob = plumbing(
        &root,
        &idx,
        &["hash-object", "-w", "--stdin"],
        Some(&receipt_bytes),
    )?;
    let index_blob = plumbing(
        &root,
        &idx,
        &["hash-object", "-w", "--stdin"],
        Some(index_json.as_bytes()),
    )?;
    match &parent {
        Some(p) => plumbing(&root, &idx, &["read-tree", p], None)?,
        None => plumbing(&root, &idx, &["read-tree", "--empty"], None)?,
    };
    for (blob, name) in [(&receipt_blob, path.as_str()), (&index_blob, INDEX_FILE)] {
        plumbing(
            &root,
            &idx,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},{name}"),
            ],
            None,
        )?;
    }
    let tree = plumbing(&root, &idx, &["write-tree"], None)?;
    let message = format!("Publish the QEDseal receipt for {}", &commit[..12]);
    let mut args = vec!["commit-tree", tree.as_str(), "-m", message.as_str()];
    if let Some(p) = &parent {
        args.extend(["-p", p.as_str()]);
    }
    let new = plumbing(&root, &idx, &args, None)?;
    // Compare-and-swap: fails if the branch moved since it was read.
    let old = parent.clone().unwrap_or_default();
    plumbing(&root, &idx, &["update-ref", &full_ref, &new, &old], None)?;

    Ok(Published {
        branch: branch.to_string(),
        commit,
        path,
        branch_commit: new,
        receipts: index.receipts.len(),
        next: format!("git push origin {branch}"),
    })
}

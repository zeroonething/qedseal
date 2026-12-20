//! Get a published receipt and the repository it describes, over git: a cached
//! clone under `$QEDSEAL_HOME/repos` (default `~/.qedseal/repos`), with the
//! `qedseal-receipts` branch fetched beside the code. The receipt is then
//! verified like a local one, trusted by the repository's own config.

use super::index::{IndexEntry, ReceiptIndex};
use super::{INDEX_FILE, RECEIPTS_BRANCH};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::scope::git;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const REMOTE_BRANCH: &str = "refs/remotes/origin/qedseal-receipts";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    /// The git URL the repository was fetched from.
    pub repository: String,
    /// The local clone, where `qedseal verify` runs.
    pub clone: PathBuf,
    pub commit: String,
    /// The receipt, written inside the clone's .git directory.
    pub receipt: PathBuf,
    pub entry: IndexEntry,
}

fn is_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// `owner/repo` becomes a GitHub URL; URLs and absolute paths pass through.
pub fn repo_url(spec: &str) -> QedResult<String> {
    let bad = || {
        QedError::new(
            ErrorKind::Usage,
            format!("{spec:?} is not a repository: use owner/repo for GitHub, or a git URL"),
        )
    };
    if spec.starts_with('-') || spec.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    if let Some((owner, repo)) = spec.split_once('/')
        && is_name(owner)
        && is_name(repo.trim_end_matches(".git"))
        && !repo.contains('/')
    {
        let repo = repo.trim_end_matches(".git");
        return Ok(format!("https://github.com/{owner}/{repo}.git"));
    }
    let is_url = ["https://", "http://", "ssh://", "git@", "file://"]
        .iter()
        .any(|p| spec.starts_with(p));
    if is_url || Path::new(spec).is_absolute() {
        return Ok(spec.to_string());
    }
    Err(bad())
}

fn repos_dir() -> QedResult<PathBuf> {
    if let Ok(home) = std::env::var("QEDSEAL_HOME") {
        // A relative home is taken from the current directory, once, so the
        // clone path means the same thing wherever git later runs.
        let home = std::path::absolute(&home)?;
        return Ok(home.join("repos"));
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| {
            QedError::new(
                ErrorKind::Io,
                "cannot find a home directory for fetched repositories; set QEDSEAL_HOME",
            )
        })?;
    Ok(PathBuf::from(home).join(".qedseal").join("repos"))
}

fn clone_dir(url: &str) -> QedResult<PathBuf> {
    let digest = hex::encode(Sha256::digest(url.as_bytes()));
    let last: String = url
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("repo")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    Ok(repos_dir()?.join(format!("{last}-{}", &digest[..12])))
}

fn short(c: &str) -> &str {
    &c[..12.min(c.len())]
}

/// Clone (or update) the repository and its receipts branch.
fn sync(url: &str) -> QedResult<PathBuf> {
    let dir = clone_dir(url)?;
    if dir.join(".git").exists() {
        git::git(&dir, &["fetch", "--quiet", "origin"])?;
    } else {
        let parent = dir
            .parent()
            .ok_or_else(|| QedError::new(ErrorKind::Internal, "clone directory has no parent"))?;
        std::fs::create_dir_all(parent)?;
        git::git(
            parent,
            &[
                "clone",
                "--quiet",
                "--no-checkout",
                "--",
                url,
                &dir.display().to_string(),
            ],
        )
        .map_err(|e| {
            QedError::new(ErrorKind::Io, format!("cannot clone {url}: {}", e.message))
                .next("check the repository name and that it is public")
        })?;
    }
    git::git(
        &dir,
        &[
            "fetch",
            "--quiet",
            "origin",
            &format!("+refs/heads/{RECEIPTS_BRANCH}:{REMOTE_BRANCH}"),
        ],
    )
    .map_err(|_| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("{url} has no {RECEIPTS_BRANCH} branch, so it has published no receipts"),
        )
        .next("publish with the GitHub Action's `publish: true`, or `qedseal publish` and `git push origin qedseal-receipts`")
    })?;
    Ok(dir)
}

fn pick<'a>(index: &'a ReceiptIndex, which: Option<&str>) -> QedResult<&'a IndexEntry> {
    let listed = || {
        let shown: Vec<&str> = index
            .receipts
            .iter()
            .take(10)
            .map(|e| short(&e.commit))
            .collect();
        format!(
            "published: {}{}",
            shown.join(", "),
            if index.receipts.len() > 10 {
                ", …"
            } else {
                ""
            }
        )
    };
    match which {
        None | Some("latest") => index.receipts.first().ok_or_else(|| {
            QedError::new(
                ErrorKind::ReceiptInvalid,
                "the receipt index lists no receipts",
            )
        }),
        Some(c) => {
            let found: Vec<&IndexEntry> = if c.len() >= 7 {
                index
                    .receipts
                    .iter()
                    .filter(|e| e.commit.starts_with(&c.to_ascii_lowercase()))
                    .collect()
            } else {
                Vec::new()
            };
            match found.as_slice() {
                [one] => Ok(one),
                [] => Err(QedError::new(
                    ErrorKind::GitRefNotFound,
                    format!("no receipt is published for {c}; {}", listed()),
                )
                .next("pass one of the published commits, or latest")),
                _ => Err(QedError::new(
                    ErrorKind::Usage,
                    format!("{c} matches more than one published commit; give more digits"),
                )),
            }
        }
    }
}

/// Fetch the receipt for `which` (a commit, a prefix of 7+ digits, or latest).
pub fn fetch_receipt(spec: &str, which: Option<&str>) -> QedResult<Fetched> {
    let url = repo_url(spec)?;
    let dir = sync(&url)?;
    let text = git::show(&dir, REMOTE_BRANCH, INDEX_FILE)?.ok_or_else(|| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("{RECEIPTS_BRANCH} has no {INDEX_FILE}"),
        )
    })?;
    let index: ReceiptIndex = serde_json::from_str(&text).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("{INDEX_FILE} cannot be read: {e}"),
        )
    })?;
    let entry = pick(&index, which)?.clone();
    let receipt_text = git::show(&dir, REMOTE_BRANCH, &entry.path)?.ok_or_else(|| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("{INDEX_FILE} lists {} but the file is missing", entry.path),
        )
    })?;
    // The commit may live on a branch the clone did not fetch.
    if git::git(
        &dir,
        &["cat-file", "-e", &format!("{}^{{commit}}", entry.commit)],
    )
    .is_err()
    {
        let _ = git::git(&dir, &["fetch", "--quiet", "origin", &entry.commit]);
    }
    let out_dir = dir.join(".git").join("qedseal-fetched");
    std::fs::create_dir_all(&out_dir)?;
    let receipt = out_dir.join(format!("{}.json", entry.commit));
    std::fs::write(&receipt, receipt_text)?;
    Ok(Fetched {
        repository: url,
        clone: dir,
        commit: entry.commit.clone(),
        receipt,
        entry,
    })
}

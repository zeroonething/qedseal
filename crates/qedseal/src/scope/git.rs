//! Thin wrappers over the `git` CLI. Read-only: nothing here changes the repo.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use std::path::Path;
use std::process::Command;

fn git_cmd(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    cmd
}

/// Run git and return stdout, or an error carrying git's stderr.
pub fn git(root: &Path, args: &[&str]) -> QedResult<String> {
    let out = git_cmd(root).args(args).output().map_err(|e| {
        QedError::new(ErrorKind::ToolMissing, format!("git: {e}")).next("install git")
    })?;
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
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn is_git_repo(root: &Path) -> bool {
    git(root, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}

pub fn require_repo(root: &Path) -> QedResult<()> {
    if is_git_repo(root) {
        Ok(())
    } else {
        Err(QedError::new(
            ErrorKind::NotAGitRepo,
            format!("{} is not inside a git repository", root.display()),
        )
        .next("git init"))
    }
}

/// The top-level directory of the repository containing `root`.
pub fn toplevel(root: &Path) -> QedResult<std::path::PathBuf> {
    require_repo(root)?;
    Ok(std::path::PathBuf::from(
        git(root, &["rev-parse", "--show-toplevel"])?.trim(),
    ))
}

/// Resolve a ref to a full commit SHA.
pub fn resolve_ref(root: &Path, r: &str) -> QedResult<String> {
    let spec = format!("{r}^{{commit}}");
    git(root, &["rev-parse", "--verify", "--quiet", &spec])
        .map(|s| s.trim().to_string())
        .map_err(|_| {
            QedError::new(
                ErrorKind::GitRefNotFound,
                format!("git ref '{r}' does not name a commit"),
            )
            .next("pass --base <ref> with a branch, tag or commit that exists")
        })
}

pub fn merge_base(root: &Path, a: &str, b: &str) -> QedResult<String> {
    Ok(git(root, &["merge-base", a, b])?.trim().to_string())
}

/// True when tracked files differ from HEAD.
pub fn is_dirty(root: &Path) -> QedResult<bool> {
    Ok(
        !git(root, &["status", "--porcelain", "--untracked-files=no"])?
            .trim()
            .is_empty(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Path at head (for deletions, the path at base).
    pub path: String,
    /// Path at base when renamed.
    pub old_path: Option<String>,
    pub status: ChangeStatus,
}

/// Files changed between two commits.
pub fn changed_files(root: &Path, base: &str, head: &str) -> QedResult<Vec<ChangedFile>> {
    let out = git(
        root,
        &["diff", "--name-status", "-M", "--no-color", base, head],
    )?;
    let mut files = Vec::new();
    for line in out.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        let Some(code) = parts.first() else { continue };
        let file = match code.chars().next() {
            Some('A') => ChangedFile {
                path: parts.get(1).unwrap_or(&"").to_string(),
                old_path: None,
                status: ChangeStatus::Added,
            },
            Some('D') => ChangedFile {
                path: parts.get(1).unwrap_or(&"").to_string(),
                old_path: None,
                status: ChangeStatus::Deleted,
            },
            Some('R') | Some('C') => ChangedFile {
                path: parts.get(2).unwrap_or(&"").to_string(),
                old_path: parts.get(1).map(|s| s.to_string()),
                status: ChangeStatus::Renamed,
            },
            Some(_) => ChangedFile {
                path: parts.get(1).unwrap_or(&"").to_string(),
                old_path: None,
                status: ChangeStatus::Modified,
            },
            None => continue,
        };
        if !file.path.is_empty() {
            files.push(file);
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// File content at a commit, or None when the file does not exist there.
pub fn show(root: &Path, rev: &str, path: &str) -> QedResult<Option<String>> {
    let spec = format!("{rev}:{path}");
    let out = git_cmd(root)
        .args(["show", &spec])
        .output()
        .map_err(|e| QedError::new(ErrorKind::ToolMissing, format!("git: {e}")))?;
    if out.status.success() {
        Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
    } else {
        Ok(None)
    }
}

/// Changed line ranges on the head side of `path` (1-based, inclusive). A pure
/// deletion is reported as the single head line where it happened.
pub fn changed_head_ranges(
    root: &Path,
    base: &str,
    head: &str,
    path: &str,
) -> QedResult<Vec<(u32, u32)>> {
    let out = git(
        root,
        &["diff", "-U0", "--no-color", "-M", base, head, "--", path],
    )?;
    Ok(parse_hunk_ranges(&out))
}

/// Parse `@@ -a,b +c,d @@` hunk headers into head-side ranges.
pub fn parse_hunk_ranges(diff: &str) -> Vec<(u32, u32)> {
    let mut ranges = Vec::new();
    for line in diff.lines() {
        let Some(rest) = line.strip_prefix("@@ ") else {
            continue;
        };
        let Some(plus) = rest.split_whitespace().find(|t| t.starts_with('+')) else {
            continue;
        };
        let plus = &plus[1..];
        let (start, count) = match plus.split_once(',') {
            Some((s, c)) => (s.parse::<u32>().unwrap_or(0), c.parse::<u32>().unwrap_or(1)),
            None => (plus.parse::<u32>().unwrap_or(0), 1),
        };
        if count == 0 {
            // Lines were removed after head line `start`.
            let at = start.max(1);
            ranges.push((at, at));
        } else {
            ranges.push((start, start + count - 1));
        }
    }
    ranges
}

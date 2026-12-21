//! Receipt v0: an in-toto Statement whose subjects pin the commit and every
//! changed file, and whose predicate is the run result (docs/receipt-format-v0.md).

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::syntax::sha256_hex;
use crate::core::types::{
    IN_TOTO_STATEMENT_TYPE, InTotoStatement, InTotoSubject, RECEIPT_PREDICATE_TYPE,
    ReceiptPredicate, RunResult,
};
use crate::scope::git;
use regex::Regex;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

/// The subject name that pins the commit.
pub const COMMIT_SUBJECT: &str = "git+commit";

fn secret_patterns() -> &'static [Regex] {
    static P: OnceLock<Vec<Regex>> = OnceLock::new();
    P.get_or_init(|| {
        [
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
            r"\bnpm_[A-Za-z0-9]{20,}\b",
            r"\bgh[pousr]_[A-Za-z0-9]{20,}\b",
            r"\bgithub_pat_[A-Za-z0-9_]{20,}\b",
            r"\bsk-[A-Za-z0-9_\-]{20,}\b",
            r"\bAKIA[0-9A-Z]{16}\b",
            r"\bxox[abpr]-[A-Za-z0-9-]{10,}\b",
            r"(?i)\b(password|passwd|secret|token|api[_-]?key)\s*[=:]\s*\S+",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("valid secret pattern"))
        .collect()
    })
}

/// Remove things that look like credentials from tool output before it is signed and shared.
pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    for re in secret_patterns() {
        out = re.replace_all(&out, "[redacted]").into_owned();
    }
    out
}

fn redact_result(mut r: RunResult) -> RunResult {
    for c in &mut r.claims {
        for s in &mut c.steps {
            s.summary = redact(&s.summary);
        }
    }
    for w in &mut r.weakenings {
        w.message = redact(&w.message);
    }
    r
}

/// Subjects: the head commit, then each changed file present at head, by
/// sha256, qedseal.config.json when it exists at head, and every Dafny model a
/// T5 step used.
pub fn subjects(
    root: &Path,
    result: &RunResult,
    changed_files: &[String],
) -> QedResult<Vec<InTotoSubject>> {
    let mut subjects = vec![InTotoSubject {
        name: COMMIT_SUBJECT.into(),
        digest: BTreeMap::from([("gitCommit".to_string(), result.head.clone())]),
    }];
    let mut files: Vec<&String> = changed_files.iter().collect();
    files.sort();
    files.dedup();
    // The config at the commit says which signers to trust, and it gives
    // every receipt at least one file subject, which a Sigstore signature
    // needs even when nothing else changed.
    let config = crate::core::config::CONFIG_FILE.to_string();
    if !files.contains(&&config) {
        files.push(&config);
    }
    let models: Vec<String> = result
        .claims
        .iter()
        .flat_map(|c| &c.steps)
        .filter(|s| s.step == crate::ladder::dafny::STEP)
        .filter_map(|s| s.details.get("model").and_then(|v| v.as_str()))
        .map(str::to_string)
        .collect();
    for m in &models {
        if !files.contains(&m) {
            files.push(m);
        }
    }
    for f in files {
        if let Some(text) = git::show(root, &result.head, f)? {
            subjects.push(InTotoSubject {
                name: f.clone(),
                digest: BTreeMap::from([("sha256".to_string(), sha256_hex(text.as_bytes()))]),
            });
        }
    }
    Ok(subjects)
}

/// Build the statement for a run of the commit currently checked out.
pub fn build_statement(
    root: &Path,
    result: &RunResult,
    created_at: &str,
) -> QedResult<InTotoStatement> {
    if result.head.ends_with("+worktree") {
        return Err(QedError::new(
            ErrorKind::Usage,
            "this run checked uncommitted changes; a receipt describes a commit",
        )
        .next("commit the change, then `qedseal run` and `qedseal receipt`"));
    }
    let head = git::resolve_ref(root, "HEAD")?;
    if head != result.head {
        return Err(QedError::new(
            ErrorKind::Usage,
            format!(
                "the last run was for {} but HEAD is {}",
                &result.head[..12.min(result.head.len())],
                &head[..12]
            ),
        )
        .next("qedseal run"));
    }
    if git::is_dirty(root)? {
        return Err(QedError::new(
            ErrorKind::Usage,
            "there are uncommitted changes since the run",
        )
        .next("commit or stash them, then `qedseal run` again"));
    }
    let changed: Vec<String> = git::changed_files(root, &result.base, &result.head)?
        .into_iter()
        .map(|f| f.path)
        .collect();
    Ok(InTotoStatement {
        type_: IN_TOTO_STATEMENT_TYPE.into(),
        subject: subjects(root, result, &changed)?,
        predicate_type: RECEIPT_PREDICATE_TYPE.into(),
        predicate: ReceiptPredicate {
            qedseal_version: crate::VERSION.into(),
            created_at: created_at.into(),
            result: redact_result(result.clone()),
        },
    })
}

//! Human approval of specs.
//!
//! Approvals live in `.qedseal/approvals.json` (committed with the code). A
//! signed approval binds a spec file's hash to the human approval key. Editing
//! the spec changes its hash, so the approval no longer applies (S3 -> S1).
//!
//! Approving needs an interactive terminal and the approval key's passphrase.
//! The MCP server sets `QEDSEAL_MCP=1` for itself; approval refuses there too.

use crate::core::config::STATE_DIR;
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::crypto::keys;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

pub const APPROVALS_FILE: &str = "approvals.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalKind {
    /// Signed with the approval key: S3.
    Signed,
    /// Recorded as reviewed by a human, without a signature: S2.
    Reviewed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub spec_file: String,
    pub spec_hash: String,
    pub approved_at: String,
    pub kind: ApprovalKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approvals {
    pub version: u32,
    pub approvals: Vec<Approval>,
}

pub fn approvals_path(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join(APPROVALS_FILE)
}

pub fn load_approvals(root: &Path) -> QedResult<Approvals> {
    let path = approvals_path(root);
    if !path.exists() {
        return Ok(Approvals {
            version: 1,
            approvals: Vec::new(),
        });
    }
    let text = std::fs::read_to_string(&path)?;
    serde_json::from_str(&text).map_err(|e| {
        QedError::new(ErrorKind::Usage, format!("approvals file is invalid: {e}"))
            .at(".qedseal/approvals.json", None)
    })
}

pub fn save_approvals(root: &Path, a: &Approvals) -> QedResult<()> {
    let path = approvals_path(root);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(a)? + "\n")?;
    Ok(())
}

/// The exact bytes an approval signature covers.
pub fn signed_message(spec_file: &str, spec_hash: &str, approved_at: &str) -> Vec<u8> {
    serde_json::json!({ "type": "qedseal.dev/approval/v0", "specFile": spec_file, "specHash": spec_hash, "approvedAt": approved_at })
        .to_string()
        .into_bytes()
}

/// Refuse unless a human is at an interactive terminal and this is not the MCP server.
pub fn ensure_interactive() -> QedResult<()> {
    if std::env::var("QEDSEAL_MCP").is_ok_and(|v| v == "1") {
        return Err(QedError::new(
            ErrorKind::ApprovalRequiresTty,
            "spec approval is not available through MCP; a human approves specs in a terminal",
        )
        .next("ask the human to run: qedseal spec approve <spec-file>"));
    }
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(QedError::new(
            ErrorKind::ApprovalRequiresTty,
            "spec approval needs an interactive terminal",
        )
        .next("ask the human to run: qedseal spec approve <spec-file>"));
    }
    Ok(())
}

pub fn now_rfc3339() -> String {
    humantime::format_rfc3339_seconds(std::time::SystemTime::now()).to_string()
}

fn record(root: &Path, approval: Approval) -> QedResult<Approval> {
    let mut all = load_approvals(root)?;
    all.version = 1;
    all.approvals.retain(|a| a.spec_file != approval.spec_file);
    all.approvals.push(approval.clone());
    all.approvals.sort_by(|a, b| a.spec_file.cmp(&b.spec_file));
    save_approvals(root, &all)?;
    Ok(approval)
}

/// Record a signed approval of `spec_file` (repo-relative) at its current hash.
/// Library entry point: callers must have checked `ensure_interactive` and
/// unlocked the key with the human's passphrase.
pub fn approve_signed(root: &Path, spec_file: &str, key: &SigningKey) -> QedResult<Approval> {
    let hash = current_hash(root, spec_file)?;
    let approved_at = now_rfc3339();
    let signature = keys::sign(key, &signed_message(spec_file, &hash, &approved_at));
    record(
        root,
        Approval {
            spec_file: spec_file.to_string(),
            spec_hash: hash,
            approved_at,
            kind: ApprovalKind::Signed,
            approver: Some(keys::key_id(&key.verifying_key())),
            signature: Some(signature),
        },
    )
}

/// Record an unsigned "reviewed" approval (S2).
pub fn approve_reviewed(root: &Path, spec_file: &str) -> QedResult<Approval> {
    let hash = current_hash(root, spec_file)?;
    record(
        root,
        Approval {
            spec_file: spec_file.to_string(),
            spec_hash: hash,
            approved_at: now_rfc3339(),
            kind: ApprovalKind::Reviewed,
            approver: None,
            signature: None,
        },
    )
}

pub fn current_hash(root: &Path, spec_file: &str) -> QedResult<String> {
    let text = std::fs::read(root.join(spec_file)).map_err(|_| {
        QedError::new(ErrorKind::SpecNotFound, format!("no spec file {spec_file}"))
            .next("qedseal spec draft --function <name>")
    })?;
    Ok(crate::core::tsparse::sha256_hex(text))
}

/// Interactive approval: checks the terminal, prompts for the passphrase,
/// unlocks the approval key and records a signed approval.
pub fn approve_interactive(root: &Path, spec_file: &str) -> QedResult<Approval> {
    ensure_interactive()?;
    let dir = keys::keys_dir()?;
    if !keys::approval_key_exists(&dir) {
        return Err(
            QedError::new(ErrorKind::KeyNotFound, "no approval key on this machine")
                .next("qedseal init (in a terminal) creates one"),
        );
    }
    let pass = rpassword::prompt_password("Approval key passphrase: ").map_err(|e| {
        QedError::new(
            ErrorKind::ApprovalFailed,
            format!("could not read the passphrase: {e}"),
        )
    })?;
    let key = keys::load_approval_key(&dir, &pass)?;
    approve_signed(root, spec_file, &key)
}

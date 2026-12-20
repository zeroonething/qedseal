//! `qedseal receipt`: sign the last run of the checked-out commit.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::{Globals, emit};
use crate::core::types::{RunResult, Verdict};
use crate::crypto::keys;
use crate::ladder::last_run_path;
use crate::receipt::{
    SignMode, build_statement, receipt_path, sign_local, sign_sigstore, write_receipt,
};
use crate::report::to_sarif;
use crate::scope::git;
use crate::spec::approve::now_rfc3339;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Where to write the receipt (default: .qedseal/receipts/<commit>.json).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Also write a SARIF 2.1.0 report to this path.
    #[arg(long)]
    pub sarif: Option<PathBuf>,
    /// How to sign: auto (Sigstore keyless when a CI OIDC token is available, else the local key), local, or sigstore.
    #[arg(long, value_enum, default_value_t = SignMode::Auto)]
    pub sign: SignMode,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptReport {
    pub receipt: String,
    pub commit: String,
    pub verdict: Verdict,
    pub signer: String,
    /// `local-key` or `sigstore`.
    pub signed_with: String,
    /// Certificate identity of a Sigstore signer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Rekor log index of a Sigstore signature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rekor_log_index: Option<u64>,
    pub claims: Vec<String>,
    pub sarif: Option<String>,
    pub next: String,
}

pub fn write_for_last_run(
    cwd: &Path,
    out: Option<&Path>,
    sarif: Option<&Path>,
    sign: SignMode,
) -> QedResult<ReceiptReport> {
    let root = git::toplevel(cwd)?;
    let last = last_run_path(&root);
    let text = std::fs::read_to_string(&last).map_err(|_| {
        QedError::new(ErrorKind::Usage, "there is no run to sign yet").next("qedseal run")
    })?;
    let result: RunResult = serde_json::from_str(&text)?;
    let statement = build_statement(&root, &result, &now_rfc3339())?;
    let receipt = match sign.resolve() {
        SignMode::Sigstore => sign_sigstore(&statement)?,
        _ => sign_local(
            &statement,
            &keys::load_or_create_receipt_key(&keys::keys_dir()?)?,
        )?,
    };
    let path = out
        .map(|p| {
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            }
        })
        .unwrap_or_else(|| receipt_path(&root, &result.head));
    write_receipt(&path, &receipt)?;
    let sarif_path = match sarif {
        Some(p) => {
            let p = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            std::fs::write(
                &p,
                serde_json::to_string_pretty(&to_sarif(&statement.predicate.result))? + "\n",
            )?;
            Some(p.display().to_string())
        }
        None => None,
    };
    let rel = path
        .strip_prefix(&root)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| path.display().to_string());
    Ok(ReceiptReport {
        receipt: rel.clone(),
        commit: result.head.clone(),
        verdict: result.verdict,
        signer: receipt.signer.keyid.clone(),
        signed_with: match receipt.signer.kind {
            crate::core::types::SignerKind::LocalKey => "local-key".into(),
            crate::core::types::SignerKind::Sigstore => "sigstore".into(),
        },
        identity: receipt.signer.identity.clone(),
        rekor_log_index: receipt
            .signer
            .sigstore_bundle
            .as_ref()
            .and_then(crate::crypto::sigstore::rekor_log_index),
        claims: result
            .claims
            .iter()
            .map(|c| {
                format!(
                    "{}/{} {} {}",
                    c.tier.map_or("--".into(), |t| t.to_string()),
                    c.spec_label,
                    c.verdict,
                    c.function.name
                )
            })
            .collect(),
        sarif: sarif_path,
        next: format!("anyone can re-check it with: qedseal verify {rel}"),
    })
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let report = write_for_last_run(
        &g.cwd,
        args.out.as_deref(),
        args.sarif.as_deref(),
        args.sign,
    )?;
    emit(g, &report, || {
        let mut s = format!(
            "receipt: {}\ncommit: {}\nverdict: {}\nsigned by: {}",
            report.receipt, report.commit, report.verdict, report.signer
        );
        if let Some(id) = &report.identity {
            s.push_str(&format!("\nidentity: {id}"));
        }
        if let Some(i) = report.rekor_log_index {
            s.push_str(&format!(
                "\nrekor: https://search.sigstore.dev/?logIndex={i}"
            ));
        }
        for c in &report.claims {
            s.push_str(&format!("\n  {c}"));
        }
        if let Some(p) = &report.sarif {
            s.push_str(&format!("\nsarif: {p}"));
        }
        s.push_str(&format!("\nnext: {}", report.next));
        s
    });
    Ok(0)
}

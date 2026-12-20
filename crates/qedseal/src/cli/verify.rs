//! `qedseal verify <receipt>`.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::core::verdict::exit_code_for;
use crate::receipt::verify::{VerifyOptions, verify_receipt};
use crate::registry::fetch::fetch_receipt;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The receipt file, e.g. .qedseal/receipts/<commit>.json; with --repo, a published commit or latest.
    pub receipt: PathBuf,
    /// Fetch the receipt from this repository's qedseal-receipts branch (owner/repo on GitHub, or a git URL) and verify it in a cached clone.
    #[arg(long)]
    pub repo: Option<String>,
    /// Only check the signature and subject digests; do not re-run the claims.
    #[arg(long)]
    pub no_rerun: bool,
    /// Trust this receipt public key (PEM) in addition to the repo's config.
    #[arg(long = "trust-key")]
    pub trust_key: Vec<PathBuf>,
    /// Link <dir>/node_modules and/or <dir>/.venv into the clean checkout instead of running verify.installCommand.
    #[arg(long)]
    pub deps_from: Option<PathBuf>,
    /// Trust this Sigstore identity (a workflow URI; without @ref it matches any ref) in addition to the repo's config.
    #[arg(long = "trust-identity")]
    pub trust_identity: Vec<String>,
    /// OIDC issuer for --trust-identity (default: GitHub Actions).
    #[arg(long)]
    pub trust_issuer: Option<String>,
    /// Check Sigstore receipts against the trust root built into qedseal instead of fetching the current one.
    #[arg(long)]
    pub offline: bool,
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let (cwd, receipt) = match &args.repo {
        Some(repo) => {
            let which = args.receipt.to_string_lossy().into_owned();
            let f = fetch_receipt(repo, Some(&which))?;
            (f.clone, f.receipt)
        }
        None => (g.cwd.clone(), args.receipt.clone()),
    };
    let report = verify_receipt(
        &cwd,
        &receipt,
        &VerifyOptions {
            rerun: !args.no_rerun,
            trust_keys: args.trust_key,
            deps_from: args.deps_from,
            trust_identities: args.trust_identity,
            trust_issuer: args.trust_issuer,
            offline_trust_root: args.offline,
        },
    )?;
    emit(g, &report, || {
        let mut s = format!(
            "{}\ncommit: {}\nsigner: {} (trusted by {})\nreceipt verdict: {}\n",
            report.summary, report.commit, report.signer, report.trusted_by, report.receipt_verdict
        );
        for d in &report.differences {
            s.push_str(&format!(
                "  differs: {} {}: receipt {} / re-run {}\n",
                d.function, d.what, d.receipt, d.rerun
            ));
        }
        s.push_str(&format!("verify: {}", report.verdict));
        s
    });
    Ok(exit_code_for(report.verdict))
}

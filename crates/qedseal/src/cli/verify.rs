//! `qedseal verify <receipt>`.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::{Globals, emit};
use crate::core::verdict::exit_code_for;
use crate::receipt::contributor::{ContributorStatus, check_contributor_receipt};
use crate::receipt::verify::{VerifyOptions, verify_receipt};
use crate::registry::fetch::fetch_receipt;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The receipt file, e.g. .qedseal/receipts/<commit>.json; with --repo, a published commit or latest; with --contributor, optional.
    pub receipt: Option<PathBuf>,
    /// Fetch the receipt from this repository's qedseal-receipts branch (owner/repo on GitHub, or a git URL) and verify it in a cached clone.
    #[arg(long)]
    pub repo: Option<String>,
    /// A contributor's receipt: check the signature against the key or certificate in the receipt and report the signer as untrusted instead of refusing it. Without a receipt, find the one the change base...HEAD added (needs --base).
    #[arg(long)]
    pub contributor: bool,
    /// With --contributor and no receipt: the pull request's base commit.
    #[arg(long)]
    pub base: Option<String>,
    /// With --contributor and no receipt: the pull request's head commit (default HEAD; in Actions, pass the pull request head, not the merge commit).
    #[arg(long, default_value = "HEAD")]
    pub head: String,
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
    let opts = VerifyOptions {
        rerun: !args.no_rerun,
        trust_keys: args.trust_key,
        deps_from: args.deps_from,
        trust_identities: args.trust_identity,
        trust_issuer: args.trust_issuer,
        offline_trust_root: args.offline,
        contributor: args.contributor,
    };
    if args.contributor && args.receipt.is_none() {
        let base = args.base.ok_or_else(|| {
            QedError::new(
                ErrorKind::Usage,
                "--contributor without a receipt needs --base <the pull request's base commit>",
            )
        })?;
        let r = check_contributor_receipt(&g.cwd, &base, &args.head, &opts)?;
        emit(g, &r, || match r.status {
            ContributorStatus::None => "the change carries no contributor receipt".into(),
            ContributorStatus::Stale => format!(
                "the contributor receipt {} is stale: {} changed after its commit",
                r.receipt.as_deref().unwrap_or(""),
                r.changed_after.join(", ")
            ),
            ContributorStatus::Invalid => format!(
                "the contributor receipt {} is not valid: {}",
                r.receipt.as_deref().unwrap_or(""),
                r.problem.as_deref().unwrap_or("")
            ),
            ContributorStatus::Checked => {
                let v = r.verify.as_ref();
                format!(
                    "{}\nsigner: {} (trusted by {})\nverify: {}",
                    v.map_or("", |v| v.summary.as_str()),
                    v.map_or("", |v| v.signer.as_str()),
                    v.map_or("", |v| v.trusted_by.as_str()),
                    v.map_or("".to_string(), |v| v.verdict.to_string())
                )
            }
        });
        // The contributor's receipt informs reviewers; the CI run decides.
        return Ok(0);
    }
    let given = args.receipt.ok_or_else(|| {
        QedError::new(ErrorKind::Usage, "which receipt? give its path")
            .next("qedseal verify .qedseal/receipts/<commit>.json")
    })?;
    let (cwd, receipt) = match &args.repo {
        Some(repo) => {
            let which = given.to_string_lossy().into_owned();
            let f = fetch_receipt(repo, Some(&which))?;
            (f.clone, f.receipt)
        }
        None => (g.cwd.clone(), given),
    };
    let report = verify_receipt(&cwd, &receipt, &opts)?;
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

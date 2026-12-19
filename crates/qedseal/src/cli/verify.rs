//! `qedseal verify <receipt>`.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::core::verdict::exit_code_for;
use crate::receipt::verify::{VerifyOptions, verify_receipt};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The receipt file, e.g. .qedseal/receipts/<commit>.json.
    pub receipt: PathBuf,
    /// Only check the signature and subject digests; do not re-run the claims.
    #[arg(long)]
    pub no_rerun: bool,
    /// Trust this receipt public key (PEM) in addition to the repo's config.
    #[arg(long = "trust-key")]
    pub trust_key: Vec<PathBuf>,
    /// Link <dir>/node_modules into the clean checkout instead of running verify.installCommand.
    #[arg(long)]
    pub deps_from: Option<PathBuf>,
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let report = verify_receipt(
        &g.cwd,
        &args.receipt,
        &VerifyOptions {
            rerun: !args.no_rerun,
            trust_keys: args.trust_key,
            deps_from: args.deps_from,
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

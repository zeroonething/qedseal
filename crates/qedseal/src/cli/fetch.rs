//! `qedseal fetch <owner/repo> [commit]`: download a published receipt.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::registry::fetch::fetch_receipt;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// owner/repo on GitHub, or a git URL.
    pub repo: String,
    /// A published commit (7+ hex digits) or latest (default).
    pub commit: Option<String>,
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let f = fetch_receipt(&args.repo, args.commit.as_deref())?;
    emit(g, &f, || {
        let claims: Vec<String> = f
            .entry
            .claims
            .iter()
            .map(|c| {
                format!(
                    "  {} {}/{} {}",
                    c.function,
                    c.tier.map_or("-".to_string(), |t| t.to_string()),
                    c.spec_label,
                    c.verdict
                )
            })
            .collect();
        format!(
            "receipt for {} ({}, {}): {}\n{}\nre-check: qedseal verify --repo {} {}",
            f.commit,
            f.entry.created_at,
            f.entry.verdict,
            f.receipt.display(),
            claims.join("\n"),
            args.repo,
            f.commit
        )
    });
    Ok(0)
}

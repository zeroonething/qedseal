//! `qedseal publish [receipt]`: add a receipt to the repository's receipts branch.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::receipt::receipt_path;
use crate::registry::{RECEIPTS_BRANCH, publish_receipt};
use crate::scope::git;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The receipt (default: .qedseal/receipts/<HEAD>.json).
    pub receipt: Option<PathBuf>,
    /// The branch that holds published receipts.
    #[arg(long, default_value = RECEIPTS_BRANCH)]
    pub branch: String,
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let receipt = match args.receipt {
        Some(p) if p.is_absolute() => p,
        Some(p) => g.cwd.join(p),
        None => {
            let root = git::toplevel(&g.cwd)?;
            let head = git::resolve_ref(&root, "HEAD")?;
            receipt_path(&root, &head)
        }
    };
    let p = publish_receipt(&g.cwd, &receipt, &args.branch)?;
    emit(g, &p, || {
        format!(
            "published {} on {} ({} receipt(s) in index.json)\nnext: {}",
            p.path, p.branch, p.receipts, p.next
        )
    });
    Ok(0)
}

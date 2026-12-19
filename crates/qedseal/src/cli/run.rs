//! `qedseal run`: the assurance ladder on the changed functions.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::core::verdict::exit_code_for;
use crate::ladder::{RunOptions, render, run_ladder};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Base ref (default: baseRef in qedseal.config.json).
    #[arg(long)]
    pub base: Option<String>,
    /// Check uncommitted changes. Quick feedback only; such a run cannot become a receipt.
    #[arg(long)]
    pub worktree: bool,
    /// Override settings.stepTimeoutMs for this run.
    #[arg(long)]
    pub step_timeout_ms: Option<u64>,
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let result = run_ladder(
        &g.cwd,
        &RunOptions {
            base: args.base,
            worktree: args.worktree,
            step_timeout_ms: args.step_timeout_ms,
            settings: None,
        },
    )?;
    emit(g, &result, || render(&result));
    Ok(exit_code_for(result.verdict))
}

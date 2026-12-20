//! `qedseal comment --from <bundle> --pr <n> --head-sha <sha>`: render the
//! comment for a fork pull request from the bundle its unprivileged job left,
//! after checking the bundle is for the pull request GitHub says triggered it.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::report::fork::{fork_markdown, load_bundle};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The bundle (qedseal-pr-bundle.json) from the pull request's run.
    #[arg(long)]
    pub from: PathBuf,
    /// The pull request number, from the triggering workflow run (not the bundle).
    #[arg(long)]
    pub pr: u64,
    /// The pull request head commit, from the triggering workflow run.
    #[arg(long)]
    pub head_sha: String,
    /// Write the Markdown here (default: stdout).
    #[arg(long)]
    pub out: Option<PathBuf>,
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let text = std::fs::read_to_string(&args.from)?;
    let bundle = load_bundle(&text, args.pr, &args.head_sha)?;
    let md = fork_markdown(&bundle);
    match &args.out {
        Some(out) => {
            std::fs::write(out, &md)?;
            emit(
                g,
                &serde_json::json!({ "out": out.display().to_string(), "pr": bundle.pr, "verdict": bundle.run.verdict }),
                || format!("wrote {}", out.display()),
            );
        }
        None => print!("{md}"),
    }
    Ok(0)
}

//! The `qedseal` command line. Every command takes `--json` and ends with one
//! of the exit codes in `core::verdict`.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::{Globals, emit_error};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

pub mod adapter;
pub mod comment;
pub mod doctor;
pub mod fetch;
pub mod init;
pub mod mcp;
pub mod publish;
pub mod receipt;
pub mod report;
pub mod run;
pub mod scope;
pub mod spec;
pub mod verify;
pub mod view;

#[derive(Debug, Parser)]
#[command(
    name = "qedseal",
    version,
    about = "Signed, re-checkable verification receipts for AI-written code."
)]
pub struct Cli {
    /// Print machine-readable JSON on stdout.
    #[arg(long, global = true)]
    pub json: bool,
    /// Run as if started in this directory.
    #[arg(short = 'C', long, global = true)]
    pub cwd: Option<PathBuf>,
    /// Log each step's command and timing to stderr.
    #[arg(long, global = true)]
    pub verbose: bool,
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Set up QEDseal in this repository.
    Init(init::Args),
    /// List the functions changed between a base ref and head.
    Scope(scope::Args),
    /// Draft, list and approve specs.
    Spec(spec::Args),
    /// Run the assurance ladder on the changed functions.
    Run(run::Args),
    /// Write a signed receipt for the last run.
    Receipt(receipt::Args),
    /// Publish a receipt to the repository's qedseal-receipts branch.
    Publish(publish::Args),
    /// Render the last run or a receipt as Markdown (PR comment) or JSON.
    Report(report::Args),
    /// Check a receipt's signature and digests, then re-run its claims.
    Verify(verify::Args),
    /// Download a repository's published receipt (from its qedseal-receipts branch).
    Fetch(fetch::Args),
    /// Render a fork pull request's comment from the bundle its CI run left (for a workflow_run job).
    Comment(comment::Args),
    /// Open a receipt in the local viewer.
    View(view::Args),
    /// Serve the QEDseal tools over MCP (stdio).
    Mcp(mcp::Args),
    /// Report versions, adapter detection and signing mode.
    Doctor(doctor::Args),
    /// Run a built-in language adapter on stdin/stdout (started by `qedseal run`).
    #[command(hide = true)]
    Adapter(adapter::Args),
}

pub fn not_implemented(cmd: &str) -> QedError {
    QedError::new(
        ErrorKind::NotImplemented,
        format!("qedseal {cmd} is not implemented yet"),
    )
}

fn dispatch(cli: Cli, g: &Globals) -> QedResult<i32> {
    match cli.command {
        Commands::Init(a) => init::run(a, g),
        Commands::Scope(a) => scope::run(a, g),
        Commands::Spec(a) => spec::run(a, g),
        Commands::Run(a) => run::run(a, g),
        Commands::Receipt(a) => receipt::run(a, g),
        Commands::Publish(a) => publish::run(a, g),
        Commands::Report(a) => report::run(a, g),
        Commands::Verify(a) => verify::run(a, g),
        Commands::Fetch(a) => fetch::run(a, g),
        Commands::Comment(a) => comment::run(a, g),
        Commands::View(a) => view::run(a, g),
        Commands::Mcp(a) => mcp::run(a, g),
        Commands::Doctor(a) => doctor::run(a, g),
        Commands::Adapter(a) => adapter::run(a, g),
    }
}

/// Parse arguments, run the command, and return the process exit code.
pub fn main() -> i32 {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() { 2 } else { 0 };
            let _ = e.print();
            return code;
        }
    };
    let cwd = cli
        .cwd
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let cwd = std::fs::canonicalize(&cwd).unwrap_or(cwd);
    let g = Globals {
        json: cli.json,
        cwd,
        verbose: cli.verbose,
    };
    match dispatch(cli, &g) {
        Ok(code) => code,
        Err(e) => emit_error(g.json, &e),
    }
}

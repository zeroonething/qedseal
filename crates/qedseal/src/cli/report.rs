//! `qedseal report [RECEIPT]`: render the last run or a receipt as Markdown
//! (a pull request comment or job summary) or JSON. Display only: it does not
//! check the signature or re-run anything, so it always exits 0 once it has
//! something to show. `qedseal verify` is what checks.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::{Globals, emit};
use crate::core::types::{RunResult, Verdict};
use crate::ladder::last_run_path;
use crate::receipt::{read_receipt, statement_unverified};
use crate::report::markdown::{ReceiptInfo, badge_url, summary, to_markdown};
use crate::scope::git;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    /// A GitHub-flavoured Markdown comment.
    #[default]
    Markdown,
    /// A JSON summary: verdict, badge, claims, weakening count, signer.
    Json,
}

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The receipt to report on (default: the last run, unsigned).
    pub receipt: Option<PathBuf>,
    /// Output format.
    #[arg(long, value_enum, default_value_t = Format::Markdown)]
    pub format: Format,
    /// Write the report here instead of printing it.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

/// What `qedseal report --out` prints about the file it wrote.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportWritten {
    pub out: String,
    pub format: &'static str,
    pub verdict: Verdict,
    pub badge_url: String,
}

fn resolve(cwd: &Path, p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// The run to show, and the receipt it came from (if any).
fn load(cwd: &Path, receipt: Option<&Path>) -> QedResult<(RunResult, Option<ReceiptInfo>)> {
    match receipt {
        Some(p) => {
            let file = read_receipt(&resolve(cwd, p))?;
            let statement = statement_unverified(&file)?;
            Ok((
                statement.predicate.result,
                Some(ReceiptInfo {
                    path: p.display().to_string(),
                    signer: file.signer,
                }),
            ))
        }
        None => {
            let root = git::toplevel(cwd)?;
            let text = std::fs::read_to_string(last_run_path(&root)).map_err(|_| {
                QedError::new(ErrorKind::Usage, "there is no run to report yet").next("qedseal run")
            })?;
            Ok((serde_json::from_str(&text)?, None))
        }
    }
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let (result, receipt) = load(&g.cwd, args.receipt.as_deref())?;
    let doc = match args.format {
        Format::Markdown => to_markdown(&result, receipt.as_ref()),
        Format::Json => serde_json::to_string_pretty(&summary(&result, receipt.as_ref()))? + "\n",
    };
    match &args.out {
        Some(out) => {
            let path = resolve(&g.cwd, out);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, &doc)?;
            let written = ReportWritten {
                out: path.display().to_string(),
                format: match args.format {
                    Format::Markdown => "markdown",
                    Format::Json => "json",
                },
                verdict: result.verdict,
                badge_url: badge_url(&result),
            };
            emit(g, &written, || {
                format!(
                    "wrote {}\nverdict: {}\nbadge: {}",
                    written.out, written.verdict, written.badge_url
                )
            });
        }
        None => print!("{doc}"),
    }
    Ok(0)
}

//! `qedseal spec list | draft | approve`.

use super::scope::scope_repo;
use crate::core::config::load_config;
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::{Globals, emit};
use crate::core::types::SpecLabel;
use crate::scope::git;
use crate::spec::approve::{self, load_approvals};
use crate::spec::draft::{Draft, draft};
use crate::spec::label::label;
use crate::spec::{spec_for_source, spec_path_for};
use clap::Subcommand;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, clap::Args)]
pub struct Args {
    #[command(subcommand)]
    pub command: SpecCommand,
}

#[derive(Debug, Subcommand)]
pub enum SpecCommand {
    /// Specs and labels for the changed functions.
    List {
        #[arg(long)]
        base: Option<String>,
    },
    /// Add a draft spec entry for a function (S1 until a human approves it).
    Draft {
        /// Function name, e.g. applyDiscount or Cart.total.
        #[arg(long)]
        function: String,
        /// Source file that defines it (default: found among the changed functions).
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        base: Option<String>,
        /// Also write a Dafny model placeholder (`<source>.qed.dfy`) for T5.
        #[arg(long)]
        t5: bool,
    },
    /// Approve a spec file (human only: needs a terminal and the approval key passphrase).
    Approve {
        /// The spec file, e.g. src/pricing.qed.ts or src/shop/pricing.qed.py.
        spec_file: String,
        /// Record an unsigned review (S2) instead of a signed approval (S3).
        #[arg(long)]
        reviewed: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecStatus {
    pub function: String,
    pub source_file: String,
    pub spec_file: String,
    pub label: SpecLabel,
    pub properties: Vec<String>,
}

pub fn list_specs(cwd: &Path, base: Option<&str>) -> QedResult<Vec<SpecStatus>> {
    let root = git::toplevel(cwd)?;
    let config = load_config(&root)?;
    let approvals = load_approvals(&root)?;
    let scope = scope_repo(&root, base, "HEAD")?;
    let mut out = Vec::new();
    for f in &scope.functions {
        let spec = spec_for_source(&root, &f.file)?;
        let key = f.name.rsplit('.').next().unwrap_or(&f.name);
        let (lbl, props) = match &spec {
            Some(s) => match s.functions.get(key) {
                Some(p) => (
                    label(&config, &approvals, &s.file, Some(&s.hash)),
                    p.iter().map(|p| p.name.clone()).collect(),
                ),
                None => (SpecLabel::S0, Vec::new()),
            },
            None => (SpecLabel::S0, Vec::new()),
        };
        out.push(SpecStatus {
            function: f.name.clone(),
            source_file: f.file.clone(),
            spec_file: spec_path_for(&f.file),
            label: lbl,
            properties: props,
        });
    }
    Ok(out)
}

pub fn draft_spec(
    cwd: &Path,
    function: &str,
    file: Option<&str>,
    base: Option<&str>,
    t5: bool,
) -> QedResult<Draft> {
    let root = git::toplevel(cwd)?;
    let source = match file {
        Some(f) => f.to_string(),
        None => {
            let scope = scope_repo(&root, base, "HEAD")?;
            let matches: Vec<_> = scope
                .functions
                .iter()
                .filter(|f| f.name == function)
                .collect();
            match matches.as_slice() {
                [one] => one.file.clone(),
                [] => {
                    return Err(QedError::new(
                        ErrorKind::Usage,
                        format!("'{function}' is not among the changed functions"),
                    )
                    .next("pass --file <source-file>, or check `qedseal scope`"));
                }
                _ => {
                    return Err(QedError::new(
                        ErrorKind::Usage,
                        format!("'{function}' is defined in more than one changed file"),
                    )
                    .next("pass --file <source-file>"));
                }
            }
        }
    };
    if t5 {
        crate::spec::draft::draft_with_model(&root, &source, function)
    } else {
        draft(&root, &source, function)
    }
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    match args.command {
        SpecCommand::List { base } => {
            let list = list_specs(&g.cwd, base.as_deref())?;
            emit(g, &list, || {
                if list.is_empty() {
                    return "no changed functions".into();
                }
                list.iter()
                    .map(|s| {
                        format!(
                            "{}  {}  {} ({} propert{})",
                            s.label,
                            s.function,
                            s.spec_file,
                            s.properties.len(),
                            if s.properties.len() == 1 { "y" } else { "ies" }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(0)
        }
        SpecCommand::Draft {
            function,
            file,
            base,
            t5,
        } => {
            let d = draft_spec(&g.cwd, &function, file.as_deref(), base.as_deref(), t5)?;
            emit(g, &d, || {
                format!(
                    "{} spec entry for {} in {}\nnext: {}",
                    if d.created_file { "created" } else { "updated" },
                    d.function,
                    d.spec_file,
                    d.next
                )
            });
            Ok(0)
        }
        SpecCommand::Approve {
            spec_file,
            reviewed,
        } => {
            // Both forms are human-only: they need a terminal and are refused under MCP.
            approve::ensure_interactive()?;
            let root = git::toplevel(&g.cwd)?;
            let a = if reviewed {
                approve::approve_reviewed(&root, &spec_file)?
            } else {
                approve::approve_interactive(&root, &spec_file)?
            };
            emit(g, &a, || {
                format!(
                    "{} {} at {}\ncommit .qedseal/approvals.json with the spec",
                    if reviewed {
                        "reviewed (S2)"
                    } else {
                        "approved and signed (S3)"
                    },
                    a.spec_file,
                    &a.spec_hash[..12]
                )
            });
            Ok(0)
        }
    }
}

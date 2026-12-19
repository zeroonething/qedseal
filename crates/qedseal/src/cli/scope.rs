//! `qedseal scope`: the functions changed between a base ref and head.

use crate::core::config::{config_path, load_config};
use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::scope::{Scope, changed_scope, git};
use std::path::Path;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Base ref (default: baseRef in qedseal.config.json, else main).
    #[arg(long)]
    pub base: Option<String>,
    /// Head ref.
    #[arg(long, default_value = "HEAD")]
    pub head: String,
}

/// The base ref to use: the explicit one, else the config's, else "main".
pub fn base_ref(root: &Path, explicit: Option<&str>) -> QedResult<String> {
    if let Some(b) = explicit {
        return Ok(b.to_string());
    }
    if config_path(root).exists() {
        return Ok(load_config(root)?.base_ref);
    }
    Ok("main".to_string())
}

pub fn scope_repo(cwd: &Path, base: Option<&str>, head: &str) -> QedResult<Scope> {
    let root = git::toplevel(cwd)?;
    let base = base_ref(&root, base)?;
    changed_scope(&root, &base, head)
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let scope = scope_repo(&g.cwd, args.base.as_deref(), &args.head)?;
    emit(g, &scope, || {
        let mut s = format!(
            "{}..{}: {} changed file(s), {} changed function(s)",
            &scope.base[..12.min(scope.base.len())],
            &scope.head[..12.min(scope.head.len())],
            scope.changed_files.len(),
            scope.functions.len()
        );
        for f in &scope.functions {
            s.push_str(&format!(
                "\n  {}:{}-{}  {}",
                f.file, f.start_line, f.end_line, f.name
            ));
        }
        s
    });
    Ok(0)
}

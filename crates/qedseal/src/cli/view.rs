//! `qedseal view <receipt>`: serve the receipt page on localhost, or write it as static HTML.

use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::viewer::{Viewer, page_for};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The receipt file.
    pub receipt: PathBuf,
    /// Port on 127.0.0.1 (0 picks a free one).
    #[arg(long, default_value_t = 0)]
    pub port: u16,
    /// Write a static HTML page here instead of serving it.
    #[arg(long)]
    pub html: Option<PathBuf>,
    /// Do not try to open a browser.
    #[arg(long)]
    pub no_open: bool,
}

fn open_browser(url: &str) {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(cmd)
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// The hosted viewer link when this receipt is published from a GitHub repository.
fn hosted_link(g: &Globals, receipt: &std::path::Path) -> Option<String> {
    let root = crate::scope::git::toplevel(&g.cwd).ok()?;
    let path = if receipt.is_absolute() {
        receipt.to_path_buf()
    } else {
        g.cwd.join(receipt)
    };
    let file = crate::receipt::read_receipt(&path).ok()?;
    let st = crate::receipt::statement_unverified(&file).ok()?;
    crate::registry::published_link(&root, &st.predicate.result.head)
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    if let Some(out) = &args.html {
        let page = page_for(&g.cwd, &args.receipt, false)?;
        std::fs::write(out, page)?;
        emit(
            g,
            &serde_json::json!({ "html": out.display().to_string() }),
            || format!("wrote {}", out.display()),
        );
        return Ok(0);
    }
    let hosted = hosted_link(g, &args.receipt);
    let viewer = Viewer::bind(&g.cwd, &args.receipt, args.port)?;
    emit(
        g,
        &serde_json::json!({ "url": viewer.url, "hosted": hosted }),
        || {
            let mut s = format!(
                "viewing {} at {} (Ctrl-C to stop)",
                args.receipt.display(),
                viewer.url
            );
            if let Some(h) = &hosted {
                s.push_str(&format!("\npublished: {h}"));
            }
            s
        },
    );
    if !args.no_open && !g.json {
        open_browser(&viewer.url);
    }
    viewer.serve(None);
    Ok(0)
}

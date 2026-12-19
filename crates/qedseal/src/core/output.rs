//! One output path for every command: JSON on stdout for agents, text for humans.

use super::errors::QedError;
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct Globals {
    pub json: bool,
    pub cwd: std::path::PathBuf,
    pub verbose: bool,
}

pub fn emit<T: Serialize>(g: &Globals, data: &T, text: impl FnOnce() -> String) {
    if g.json {
        match serde_json::to_string_pretty(data) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("internal: could not serialize output: {e}"),
        }
    } else {
        println!("{}", text());
    }
}

/// Report an error in the same shape for every command; returns the exit code.
pub fn emit_error(json: bool, err: &QedError) -> i32 {
    if json {
        let wrapped = serde_json::json!({ "error": err });
        println!(
            "{}",
            serde_json::to_string_pretty(&wrapped).unwrap_or_else(|_| "{\"error\":{}}".into())
        );
    } else {
        eprintln!("{err}");
        if let Some(next) = &err.next {
            eprintln!("next: {next}");
        }
    }
    err.kind.exit_code()
}

pub fn verbose(g: &Globals, msg: impl AsRef<str>) {
    if g.verbose {
        eprintln!("[qedseal] {}", msg.as_ref());
    }
}

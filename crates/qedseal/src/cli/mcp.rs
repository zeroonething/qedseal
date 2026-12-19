//! `qedseal mcp`: serve the QEDseal tools over MCP (stdio).

use crate::core::errors::QedResult;
use crate::core::output::Globals;
use crate::mcp::serve_stdio;

#[derive(Debug, clap::Args)]
pub struct Args {}

pub fn run(_args: Args, g: &Globals) -> QedResult<i32> {
    serve_stdio(g.cwd.clone())?;
    Ok(0)
}

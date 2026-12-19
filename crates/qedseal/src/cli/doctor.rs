use crate::core::errors::QedResult;
use crate::core::output::Globals;

#[derive(Debug, clap::Args)]
pub struct Args {}

pub fn run(_args: Args, _g: &Globals) -> QedResult<i32> {
    Err(super::not_implemented("doctor"))
}

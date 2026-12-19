//! Change scoping: what changed between a base ref and head.

pub mod changed;
pub mod git;

pub use changed::{FoundFunction, Scope, changed_scope, functions_in, is_source_file};

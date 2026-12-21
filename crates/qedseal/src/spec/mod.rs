//! Specs: discovery, drafting, human approval, and S0-S3 labels.

pub mod approve;
pub mod discover;
pub mod draft;
pub mod label;
pub mod native;
pub mod native_draft;
pub mod pydiscover;

pub use discover::{
    SpecFile, SpecProperty, parse_spec, source_path_for, spec_for_source, spec_path_for,
};

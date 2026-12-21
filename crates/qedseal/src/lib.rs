//! QEDseal: signed, re-checkable verification receipts for AI-written code.
//!
//! The core is language-neutral. Language adapters are separate processes
//! that speak the adapter protocol (docs/adapter-protocol.md).

pub mod adapter;
pub mod agents_block;
pub mod cli;
pub mod core;
pub mod crypto;
pub mod ladder;
pub mod mcp;
pub mod native;
pub mod receipt;
pub mod registry;
pub mod report;
pub mod scope;
pub mod spec;
pub mod viewer;
pub mod weaken;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! Adapters are separate processes speaking docs/adapter-protocol.md.

pub mod client;

pub use client::{AdapterClient, DetectResult};

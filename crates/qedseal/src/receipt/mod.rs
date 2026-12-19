//! Receipts: build, sign, and (in verify.rs) check them.

pub mod build;
pub mod sign;
pub mod verify;

pub use build::{build_statement, redact};
pub use sign::{
    read_receipt, receipt_path, receipts_dir, sign_local, statement_unverified, write_receipt,
};

//! Public receipts: a repository keeps its published receipts and an index of
//! them on an orphan branch (`qedseal-receipts`), so anyone can look them up by
//! owner/repo without a server (docs/receipt-registry.md).

pub mod fetch;
pub mod index;
pub mod publish;

pub use index::{INDEX_SCHEMA, IndexClaim, IndexEntry, IndexSigner, ReceiptIndex};
pub use publish::{Published, publish_receipt};

/// The branch that holds published receipts.
pub const RECEIPTS_BRANCH: &str = "qedseal-receipts";
/// The index file at the root of that branch.
pub const INDEX_FILE: &str = "index.json";

/// Where a receipt for `commit` lives on the receipts branch.
pub fn receipt_path_on_branch(commit: &str) -> String {
    format!("receipts/{commit}.json")
}

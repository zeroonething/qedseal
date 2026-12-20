//! `index.json` v0: the list of published receipts, newest first
//! (docs/schemas/receipt-index-v0.schema.json).

use crate::core::types::{InTotoStatement, ReceiptFile, SignerKind, SpecLabel, Tier, Verdict};
use serde::{Deserialize, Serialize};

pub const INDEX_SCHEMA: &str = "https://qedseal.dev/receipt-index/v0";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptIndex {
    pub schema: String,
    pub updated_at: String,
    pub receipts: Vec<IndexEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexEntry {
    /// The commit the receipt is about (40 hex).
    pub commit: String,
    /// Path of the receipt on the receipts branch.
    pub path: String,
    pub created_at: String,
    pub verdict: Verdict,
    pub adapter: String,
    pub qedseal_version: String,
    pub weakenings: usize,
    pub claims: Vec<IndexClaim>,
    pub signer: IndexSigner,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexClaim {
    /// `file#name`.
    pub function: String,
    /// Highest tier reached; None when T0 was not accepted.
    pub tier: Option<Tier>,
    pub spec_label: SpecLabel,
    pub verdict: Verdict,
}

/// Who signed, as the receipt says. The index is a convenience: verifiers
/// check the receipt itself, never trust these fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSigner {
    pub kind: SignerKind,
    pub keyid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
}

impl ReceiptIndex {
    pub fn empty(now: &str) -> ReceiptIndex {
        ReceiptIndex {
            schema: INDEX_SCHEMA.to_string(),
            updated_at: now.to_string(),
            receipts: Vec::new(),
        }
    }

    /// Put `entry` first, dropping any earlier entry for the same commit.
    pub fn insert(&mut self, entry: IndexEntry, now: &str) {
        self.receipts.retain(|e| e.commit != entry.commit);
        self.receipts.insert(0, entry);
        self.updated_at = now.to_string();
    }
}

impl IndexEntry {
    pub fn from_receipt(receipt: &ReceiptFile, st: &InTotoStatement, path: String) -> IndexEntry {
        let r = &st.predicate.result;
        IndexEntry {
            commit: r.head.clone(),
            path,
            created_at: st.predicate.created_at.clone(),
            verdict: r.verdict,
            adapter: r.adapter.clone(),
            qedseal_version: st.predicate.qedseal_version.clone(),
            weakenings: r.weakenings.len(),
            claims: r
                .claims
                .iter()
                .map(|c| IndexClaim {
                    function: format!("{}#{}", c.function.file, c.function.name),
                    tier: c.tier,
                    spec_label: c.spec_label,
                    verdict: c.verdict,
                })
                .collect(),
            signer: IndexSigner {
                kind: receipt.signer.kind,
                keyid: receipt.signer.keyid.clone(),
                identity: receipt.signer.identity.clone(),
                issuer: receipt.signer.issuer.clone(),
            },
        }
    }
}

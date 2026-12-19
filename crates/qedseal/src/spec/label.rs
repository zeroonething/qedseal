//! S0-S3: how much a human stands behind a spec.

use super::approve::{ApprovalKind, Approvals, signed_message};
use crate::core::config::{KeyRole, QedConfig};
use crate::core::types::SpecLabel;
use crate::crypto::keys;

/// Label a spec file whose current content hashes to `current_hash`.
/// `current_hash` is None when there is no spec (S0).
///
/// - S3: a signed approval of exactly this hash, by a key the config trusts for approvals.
/// - S2: a reviewed (unsigned) approval of exactly this hash.
/// - S1: a spec exists but nothing above applies (never approved, edited since, or signed by an untrusted key).
pub fn label(
    config: &QedConfig,
    approvals: &Approvals,
    spec_file: &str,
    current_hash: Option<&str>,
) -> SpecLabel {
    let Some(hash) = current_hash else {
        return SpecLabel::S0;
    };
    let Some(a) = approvals
        .approvals
        .iter()
        .find(|a| a.spec_file == spec_file && a.spec_hash == hash)
    else {
        return SpecLabel::S1;
    };
    match a.kind {
        ApprovalKind::Reviewed => SpecLabel::S2,
        ApprovalKind::Signed => {
            let (Some(approver), Some(sig)) = (&a.approver, &a.signature) else {
                return SpecLabel::S1;
            };
            let msg = signed_message(&a.spec_file, &a.spec_hash, &a.approved_at);
            let trusted = config
                .trusted(KeyRole::Approval)
                .filter(|k| &k.keyid == approver)
                .any(|k| keys::verify(&k.public_key_pem, &msg, sig).is_ok());
            if trusted {
                SpecLabel::S3
            } else {
                SpecLabel::S1
            }
        }
    }
}

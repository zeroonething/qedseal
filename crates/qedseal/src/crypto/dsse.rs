//! DSSE envelopes (https://github.com/secure-systems-lab/dsse).

use super::keys;
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::{DsseEnvelope, DsseSignature};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::SigningKey;

/// Pre-authentication encoding: `DSSEv1 SP len(type) SP type SP len(body) SP body`.
pub fn pae(payload_type: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "DSSEv1 {} {} {} ",
        payload_type.len(),
        payload_type,
        payload.len()
    )
    .into_bytes();
    out.extend_from_slice(payload);
    out
}

pub fn sign_envelope(payload_type: &str, payload: &[u8], key: &SigningKey) -> DsseEnvelope {
    let keyid = keys::key_id(&key.verifying_key());
    DsseEnvelope {
        payload_type: payload_type.to_string(),
        payload: B64.encode(payload),
        signatures: vec![DsseSignature {
            keyid,
            sig: keys::sign(key, &pae(payload_type, payload)),
        }],
    }
}

pub fn decode_payload(env: &DsseEnvelope) -> QedResult<Vec<u8>> {
    B64.decode(&env.payload)
        .map_err(|_| QedError::new(ErrorKind::ReceiptInvalid, "envelope payload is not base64"))
}

/// Verify the envelope against `public_key_pem`. Returns the decoded payload.
/// At least one signature must be by that key and valid.
pub fn verify_envelope(env: &DsseEnvelope, public_key_pem: &str) -> QedResult<Vec<u8>> {
    let payload = decode_payload(env)?;
    let vk = keys::verifying_key_from_pem(public_key_pem)?;
    let keyid = keys::key_id(&vk);
    let message = pae(&env.payload_type, &payload);
    let mut saw_key = false;
    for s in env.signatures.iter().filter(|s| s.keyid == keyid) {
        saw_key = true;
        if keys::verify(public_key_pem, &message, &s.sig).is_ok() {
            return Ok(payload);
        }
    }
    if saw_key {
        Err(QedError::new(
            ErrorKind::SignatureInvalid,
            "the envelope signature does not match its payload",
        ))
    } else {
        Err(QedError::new(
            ErrorKind::SignatureInvalid,
            format!("no signature by key {keyid}"),
        ))
    }
}

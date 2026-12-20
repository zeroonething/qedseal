//! Signing receipts and reading them back.

use crate::core::config::STATE_DIR;
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::{
    DSSE_PAYLOAD_TYPE, InTotoStatement, RECEIPT_MEDIA_TYPE, ReceiptFile, ReceiptSigner, SignerKind,
};
use crate::crypto::{dsse, keys, sigstore};
use ed25519_dalek::SigningKey;
use std::path::{Path, PathBuf};

pub fn receipts_dir(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join("receipts")
}

pub fn receipt_path(root: &Path, head: &str) -> PathBuf {
    receipts_dir(root).join(format!("{head}.json"))
}

/// Sign a statement with a local Ed25519 key.
pub fn sign_local(statement: &InTotoStatement, key: &SigningKey) -> QedResult<ReceiptFile> {
    let payload = serde_json::to_vec(statement)?;
    let envelope = dsse::sign_envelope(DSSE_PAYLOAD_TYPE, &payload, key);
    let vk = key.verifying_key();
    Ok(ReceiptFile {
        media_type: RECEIPT_MEDIA_TYPE.into(),
        envelope,
        signer: ReceiptSigner {
            kind: SignerKind::LocalKey,
            keyid: keys::key_id(&vk),
            public_key_pem: Some(keys::public_key_pem(&vk)?),
            sigstore_bundle: None,
            identity: None,
            issuer: None,
        },
    })
}

/// Sign a statement keylessly with Sigstore (CI OIDC identity, Fulcio, Rekor).
pub fn sign_sigstore(statement: &InTotoStatement) -> QedResult<ReceiptFile> {
    let payload = serde_json::to_vec(statement)?;
    let sig = sigstore::sign_statement(payload.clone())?;
    if dsse::decode_payload(&sig.envelope)? != payload {
        return Err(QedError::new(
            ErrorKind::Internal,
            "the Sigstore bundle does not hold the statement that was signed",
        ));
    }
    Ok(ReceiptFile {
        media_type: RECEIPT_MEDIA_TYPE.into(),
        envelope: sig.envelope,
        signer: ReceiptSigner {
            kind: SignerKind::Sigstore,
            keyid: sig.keyid,
            public_key_pem: None,
            sigstore_bundle: Some(sig.bundle),
            identity: Some(sig.identity),
            issuer: Some(sig.issuer),
        },
    })
}

/// How `qedseal receipt` signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignMode {
    /// Sigstore when a CI OIDC token is available, the local key otherwise.
    #[default]
    Auto,
    /// The local Ed25519 receipt key.
    Local,
    /// Sigstore keyless: the CI OIDC identity (GitHub Actions `id-token: write`), or outside CI a browser login.
    Sigstore,
}

impl SignMode {
    /// The mode `auto` resolves to here and now.
    pub fn resolve(self) -> SignMode {
        match self {
            SignMode::Auto if sigstore::actions_oidc_available() => SignMode::Sigstore,
            SignMode::Auto => SignMode::Local,
            m => m,
        }
    }
}

pub fn write_receipt(path: &Path, receipt: &ReceiptFile) -> QedResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(receipt)? + "\n")?;
    Ok(())
}

pub fn read_receipt(path: &Path) -> QedResult<ReceiptFile> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("cannot read {}: {e}", path.display()),
        )
    })?;
    let r: ReceiptFile = serde_json::from_str(&text).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("{} is not a QEDseal receipt: {e}", path.display()),
        )
    })?;
    if r.media_type != RECEIPT_MEDIA_TYPE {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("unsupported receipt media type {}", r.media_type),
        ));
    }
    Ok(r)
}

/// Decode the statement without checking the signature (for display only).
pub fn statement_unverified(r: &ReceiptFile) -> QedResult<InTotoStatement> {
    let payload = dsse::decode_payload(&r.envelope)?;
    serde_json::from_slice(&payload).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("the receipt payload is not an in-toto statement: {e}"),
        )
    })
}

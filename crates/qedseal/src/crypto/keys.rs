//! Ed25519 keys.
//!
//! Two roles, two keys:
//! - the **receipt key** signs receipts. It is stored unencrypted so agents can
//!   produce receipts unattended. A receipt signature says which machine ran
//!   the checks, nothing more.
//! - the **approval key** signs spec approvals. It is encrypted with a
//!   passphrase that only the human knows and is only ever unlocked in an
//!   interactive terminal. That is what keeps an agent from approving its own spec.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use pkcs8::LineEnding;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const RECEIPT_KEY_FILE: &str = "receipt.key";
pub const APPROVAL_KEY_FILE: &str = "approval.key";
pub const APPROVAL_PUBLIC_FILE: &str = "approval.pub";

/// `$QEDSEAL_HOME/keys`, else `~/.qedseal/keys`.
pub fn keys_dir() -> QedResult<PathBuf> {
    if let Ok(home) = std::env::var("QEDSEAL_HOME") {
        return Ok(PathBuf::from(home).join("keys"));
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| {
            QedError::new(
                ErrorKind::KeyNotFound,
                "cannot find a home directory for keys; set QEDSEAL_HOME",
            )
        })?;
    Ok(PathBuf::from(home).join(".qedseal").join("keys"))
}

pub fn generate() -> QedResult<SigningKey> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed)
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("random: {e}")))?;
    Ok(SigningKey::from_bytes(&seed))
}

pub fn public_key_pem(key: &VerifyingKey) -> QedResult<String> {
    key.to_public_key_pem(LineEnding::LF)
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("encode public key: {e}")))
}

pub fn verifying_key_from_pem(pem: &str) -> QedResult<VerifyingKey> {
    VerifyingKey::from_public_key_pem(pem)
        .map_err(|e| QedError::new(ErrorKind::SignatureInvalid, format!("bad public key: {e}")))
}

/// `ed25519:` + the first 16 hex chars of sha256(SPKI DER).
pub fn key_id(key: &VerifyingKey) -> String {
    let der = key
        .to_public_key_der()
        .map(|d| d.as_bytes().to_vec())
        .unwrap_or_else(|_| key.as_bytes().to_vec());
    format!("ed25519:{}", &hex::encode(Sha256::digest(der))[..16])
}

pub fn sign(key: &SigningKey, message: &[u8]) -> String {
    B64.encode(key.sign(message).to_bytes())
}

/// Check a base64 signature against a PEM public key.
pub fn verify(public_pem: &str, message: &[u8], sig_b64: &str) -> QedResult<()> {
    let key = verifying_key_from_pem(public_pem)?;
    let bytes = B64
        .decode(sig_b64)
        .map_err(|_| QedError::new(ErrorKind::SignatureInvalid, "signature is not base64"))?;
    let sig = Signature::from_slice(&bytes).map_err(|_| {
        QedError::new(
            ErrorKind::SignatureInvalid,
            "signature has the wrong length",
        )
    })?;
    key.verify(message, &sig)
        .map_err(|_| QedError::new(ErrorKind::SignatureInvalid, "signature does not match"))
}

#[cfg(unix)]
fn restrict(path: &Path) -> QedResult<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_path: &Path) -> QedResult<()> {
    Ok(())
}

fn write_secret(path: &Path, text: &str) -> QedResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)?;
    restrict(path)
}

/// Load the receipt key, creating it on first use.
pub fn load_or_create_receipt_key(dir: &Path) -> QedResult<SigningKey> {
    let path = dir.join(RECEIPT_KEY_FILE);
    if path.exists() {
        let pem = std::fs::read_to_string(&path)?;
        return SigningKey::from_pkcs8_pem(&pem).map_err(|e| {
            QedError::new(
                ErrorKind::KeyNotFound,
                format!("{} is not an Ed25519 PKCS#8 key: {e}", path.display()),
            )
        });
    }
    let key = generate()?;
    let pem = key
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("encode key: {e}")))?;
    write_secret(&path, &pem)?;
    Ok(key)
}

pub fn approval_key_exists(dir: &Path) -> bool {
    dir.join(APPROVAL_KEY_FILE).exists()
}

/// Create the passphrase-encrypted approval key. Refuses to overwrite one.
pub fn create_approval_key(dir: &Path, passphrase: &str) -> QedResult<SigningKey> {
    let path = dir.join(APPROVAL_KEY_FILE);
    if path.exists() {
        return Err(QedError::new(
            ErrorKind::Usage,
            format!("{} already exists", path.display()),
        ));
    }
    if passphrase.chars().count() < 8 {
        return Err(QedError::new(
            ErrorKind::Usage,
            "the approval passphrase must be at least 8 characters",
        ));
    }
    let key = generate()?;
    let der = key
        .to_pkcs8_der()
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("encode key: {e}")))?;
    let info = pkcs8::PrivateKeyInfoRef::try_from(der.as_bytes())
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("key info: {e}")))?;
    // PBES2 with the crate's recommended KDF and cipher, fresh random salt and IV.
    let encrypted = info
        .encrypt(passphrase.as_bytes())
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("encrypt key: {e}")))?;
    let pem = encrypted
        .to_pem("ENCRYPTED PRIVATE KEY", LineEnding::LF)
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("encode key: {e}")))?;
    write_secret(&path, &pem)?;
    // The public half is stored in the clear so `init` can trust it without the passphrase.
    std::fs::write(
        dir.join(APPROVAL_PUBLIC_FILE),
        public_key_pem(&key.verifying_key())?,
    )?;
    Ok(key)
}

/// The approval key's public half, if an approval key exists on this machine.
pub fn approval_public_key_pem(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(APPROVAL_PUBLIC_FILE)).ok()
}

/// Unlock the approval key with the human's passphrase.
pub fn load_approval_key(dir: &Path, passphrase: &str) -> QedResult<SigningKey> {
    let path = dir.join(APPROVAL_KEY_FILE);
    let pem = std::fs::read_to_string(&path).map_err(|_| {
        QedError::new(
            ErrorKind::KeyNotFound,
            format!("no approval key at {}", path.display()),
        )
        .next("qedseal init (in a terminal) creates one")
    })?;
    SigningKey::from_pkcs8_encrypted_pem(&pem, passphrase.as_bytes()).map_err(|_| {
        QedError::new(
            ErrorKind::ApprovalFailed,
            "wrong passphrase, or the approval key is damaged",
        )
    })
}

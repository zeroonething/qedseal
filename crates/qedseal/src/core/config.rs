//! `qedseal.config.json`: language-neutral settings plus an opaque block the
//! adapter owns.

use super::errors::{ErrorKind, QedError, QedResult};
use super::types::RunSettings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "qedseal.config.json";
/// Repo-local state: approvals and receipts live here and are committed.
pub const STATE_DIR: &str = ".qedseal";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyRole {
    /// Machine key that signs receipts. Agents may use it.
    Receipt,
    /// Human key that signs spec approvals. Passphrase-protected, TTY only.
    Approval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedKey {
    pub keyid: String,
    pub role: KeyRole,
    pub public_key_pem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

/// A keyless (Sigstore) signer trusted to sign receipts: the certificate's
/// OIDC issuer and identity. An identity without `@` is a workflow trusted at
/// any ref, e.g. `https://github.com/o/r/.github/workflows/qedseal.yml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedIdentity {
    pub role: KeyRole,
    pub issuer: String,
    pub identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterConfig {
    /// Adapter id recorded in receipts, e.g. "typescript".
    pub id: String,
    /// The adapter process to spawn, run from the repo root. Any program that
    /// speaks docs/adapter-protocol.md works here.
    pub command: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyConfig {
    /// Run in a fresh checkout before re-running claims, e.g. ["npm", "ci"].
    pub install_command: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QedConfig {
    pub version: u32,
    pub adapter: AdapterConfig,
    /// Default base ref for change scoping.
    pub base_ref: String,
    #[serde(default)]
    pub settings: RunSettings,
    #[serde(default)]
    pub trusted_keys: Vec<TrustedKey>,
    /// Sigstore identities trusted to sign receipts (CI workflows).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_identities: Vec<TrustedIdentity>,
    pub verify: VerifyConfig,
    /// Opaque settings passed to the adapter unchanged (e.g. tsconfig, testCommand).
    #[serde(default)]
    pub adapter_config: serde_json::Value,
}

impl QedConfig {
    pub fn typescript_default() -> Self {
        QedConfig {
            version: 1,
            adapter: AdapterConfig {
                id: "typescript".into(),
                command: vec![
                    "node".into(),
                    "node_modules/@qedseal/typescript/dist/main.js".into(),
                ],
            },
            base_ref: "main".into(),
            settings: RunSettings::default(),
            trusted_keys: Vec::new(),
            trusted_identities: Vec::new(),
            verify: VerifyConfig {
                install_command: vec!["npm".into(), "ci".into()],
            },
            adapter_config: serde_json::json!({}),
        }
    }

    pub fn trusted(&self, role: KeyRole) -> impl Iterator<Item = &TrustedKey> {
        self.trusted_keys.iter().filter(move |k| k.role == role)
    }
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join(CONFIG_FILE)
}

pub fn load_config(root: &Path) -> QedResult<QedConfig> {
    let path = config_path(root);
    let text = std::fs::read_to_string(&path).map_err(|_| {
        QedError::new(
            ErrorKind::NotInitialized,
            format!("no {CONFIG_FILE} in {}", root.display()),
        )
        .next("qedseal init")
    })?;
    let config: QedConfig = serde_json::from_str(&text).map_err(|e| {
        QedError::new(ErrorKind::Usage, format!("{CONFIG_FILE} is invalid: {e}"))
            .at(CONFIG_FILE, None)
    })?;
    if config.version != 1 {
        return Err(QedError::new(
            ErrorKind::Usage,
            format!("{CONFIG_FILE} has unsupported version {}", config.version),
        )
        .at(CONFIG_FILE, None));
    }
    Ok(config)
}

pub fn save_config(root: &Path, config: &QedConfig) -> QedResult<()> {
    let text = serde_json::to_string_pretty(config)? + "\n";
    std::fs::write(config_path(root), text)?;
    Ok(())
}

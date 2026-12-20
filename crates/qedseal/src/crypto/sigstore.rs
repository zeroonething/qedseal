//! Keyless Sigstore signing and verification of receipt statements.
//!
//! Signing takes the ambient OIDC token of a CI job (GitHub Actions with
//! `permissions: id-token: write`), gets a short-lived Fulcio certificate for
//! the workflow identity, signs the in-toto statement as a DSSE envelope and
//! records it in Rekor. The Sigstore bundle that comes back is stored in the
//! receipt, so anyone can check it later without a key of ours.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::DsseEnvelope;
use crate::crypto::dsse;
use sha2::{Digest, Sha256};
use sigstore_sign::oidc::IdentityToken;
use sigstore_sign::{SigningContext, SigstoreInstance};
use sigstore_verify::crypto::parse_certificate_info;
use sigstore_verify::trust_root::TrustedRoot;
use sigstore_verify::types::{Artifact, Bundle};
use sigstore_verify::{VerificationPolicy, Verifier};
use std::future::Future;

/// GitHub's OIDC issuer for Actions workflow identities.
pub const GITHUB_ACTIONS_ISSUER: &str = "https://token.actions.githubusercontent.com";

/// Whether this process can ask for a GitHub Actions OIDC token.
pub fn actions_oidc_available() -> bool {
    [
        "ACTIONS_ID_TOKEN_REQUEST_URL",
        "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
    ]
    .iter()
    .all(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
}

/// What a keyless signature leaves in the receipt.
#[derive(Debug, Clone)]
pub struct SigstoreSignature {
    /// The Sigstore bundle (v0.3 JSON) as stored in the receipt.
    pub bundle: serde_json::Value,
    /// The bundle's DSSE envelope, in the receipt's own envelope shape.
    pub envelope: DsseEnvelope,
    /// `sigstore:` plus the first 16 hex digits of the certificate's SHA-256.
    pub keyid: String,
    /// The certificate's SAN, e.g. a workflow URI with its ref.
    pub identity: String,
    /// The OIDC issuer recorded in the certificate.
    pub issuer: String,
}

/// Run a future to completion on a runtime of its own, on a thread of its own,
/// so callers inside another runtime (the MCP server) can use it too.
fn block_on<F, T>(fut: F) -> QedResult<T>
where
    F: Future<Output = QedResult<T>> + Send + 'static,
    T: Send + 'static,
{
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| QedError::new(ErrorKind::Internal, format!("tokio runtime: {e}")))?
            .block_on(fut)
    })
    .join()
    .map_err(|_| QedError::new(ErrorKind::Internal, "the Sigstore thread panicked"))?
}

fn signing_failed(what: impl std::fmt::Display) -> QedError {
    QedError::new(
        ErrorKind::SigningFailed,
        format!("Sigstore keyless signing failed: {what}"),
    )
    .next("retry, or sign with the local key: qedseal receipt --sign local")
}

/// Where a keyless signature's identity comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenFlow {
    /// The CI job's own OIDC token (GitHub Actions with `id-token: write`).
    Ambient,
    /// A person logs in to Sigstore's OAuth provider in a browser; with
    /// `out_of_band` they paste a code instead of a local redirect.
    Interactive { out_of_band: bool },
    /// No identity can be had here, and why.
    Unavailable(String),
}

/// Pick the token flow from the facts of the environment.
pub fn choose_token_flow(
    ci_oidc: bool,
    mcp: bool,
    ci: bool,
    terminal: bool,
    out_of_band: bool,
) -> TokenFlow {
    if ci_oidc {
        TokenFlow::Ambient
    } else if mcp {
        TokenFlow::Unavailable(
            "Sigstore signing outside CI needs a person at a browser, which an MCP agent cannot do; a human runs `qedseal receipt --sign sigstore` in a terminal".into(),
        )
    } else if ci {
        TokenFlow::Unavailable(
            "no OIDC identity token: keyless signing in CI runs in GitHub Actions with `permissions: id-token: write`".into(),
        )
    } else if !terminal {
        TokenFlow::Unavailable(
            "Sigstore signing outside CI logs you in through a browser, which needs a terminal; run `qedseal receipt --sign sigstore` in one".into(),
        )
    } else {
        TokenFlow::Interactive { out_of_band }
    }
}

fn current_token_flow() -> TokenFlow {
    use std::io::IsTerminal;
    let set = |v: &str| std::env::var(v).is_ok_and(|s| !s.is_empty() && s != "false" && s != "0");
    choose_token_flow(
        actions_oidc_available(),
        set("QEDSEAL_MCP"),
        set("CI") || set("GITHUB_ACTIONS"),
        std::io::stdin().is_terminal() && std::io::stderr().is_terminal(),
        set("QEDSEAL_SIGSTORE_OOB"),
    )
}

/// Talks to the person on stderr, so `--json` output stays clean.
struct TerminalLogin;

impl sigstore_sign::oidc::HtmlTemplates for TerminalLogin {}

impl sigstore_sign::oidc::AuthCallback for TerminalLogin {
    fn auth_url_ready(&self, url: &str, mode: sigstore_sign::oidc::AuthMode) {
        match mode {
            sigstore_sign::oidc::AuthMode::BrowserRedirect => eprintln!(
                "Opening a browser to log in to Sigstore. If it does not open, visit:\n  {url}"
            ),
            _ => eprintln!("Open this link in a browser to log in to Sigstore:\n  {url}"),
        }
    }

    fn prompt_for_code(&self) -> std::io::Result<sigstore_sign::oidc::SecretString> {
        use std::io::Write;
        eprint!("Paste the verification code: ");
        std::io::stderr().flush()?;
        let mut code = String::new();
        std::io::stdin().read_line(&mut code)?;
        Ok(sigstore_sign::oidc::SecretString::new(code.trim()))
    }
}

/// Sign an in-toto statement keylessly: with the CI job's identity, or, outside
/// CI, with the identity a person logs in with in a browser.
pub fn sign_statement(statement: Vec<u8>) -> QedResult<SigstoreSignature> {
    let flow = current_token_flow();
    if let TokenFlow::Unavailable(reason) = &flow {
        return Err(QedError::new(ErrorKind::SigningFailed, reason.clone())
            .next("qedseal receipt --sign local"));
    }
    let bundle = block_on(async move {
        let context = match SigningContext::production().await {
            Ok(c) => c,
            Err(_) => SigningContext::from_embedded(SigstoreInstance::PublicGood)
                .map_err(signing_failed)?,
        };
        let token = match flow {
            TokenFlow::Interactive { out_of_band } => {
                use sigstore_sign::oidc::{AuthOptions, OAuthClient, OAuthConfig};
                OAuthClient::new(OAuthConfig::dex(SIGSTORE_OAUTH_URL))
                    .map_err(signing_failed)?
                    .authenticate_with_options(
                        TerminalLogin,
                        AuthOptions::new().with_force_oob(out_of_band),
                    )
                    .await
                    .map_err(signing_failed)?
            }
            _ => IdentityToken::detect_ambient()
                .await
                .map_err(signing_failed)?
                .ok_or_else(|| {
                    QedError::new(
                        ErrorKind::SigningFailed,
                        "no OIDC identity token: keyless signing runs in GitHub Actions with `permissions: id-token: write`",
                    )
                    .next("qedseal receipt --sign local")
                })?,
        };
        context
            .signer(token)
            .sign_raw_statement(&statement)
            .await
            .map_err(signing_failed)
    })?;
    signature_from_bundle(&bundle)
}

/// Sigstore's public-good OAuth provider (Dex), for logins outside CI.
pub const SIGSTORE_OAUTH_URL: &str = "https://oauth2.sigstore.dev/auth";

/// Read what the receipt records from a bundle.
pub fn signature_from_bundle(bundle: &Bundle) -> QedResult<SigstoreSignature> {
    let json = bundle
        .to_json()
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("bundle JSON: {e}")))?;
    let value: serde_json::Value = serde_json::from_str(&json)?;
    let envelope = envelope_of(&value)?;
    let cert = bundle.signing_certificate().ok_or_else(|| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            "the Sigstore bundle has no signing certificate",
        )
    })?;
    let info = parse_certificate_info(cert).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("the Sigstore certificate cannot be read: {e}"),
        )
    })?;
    let digest = hex::encode(Sha256::digest(cert.as_bytes()));
    Ok(SigstoreSignature {
        bundle: value,
        envelope,
        keyid: format!("sigstore:{}", &digest[..16]),
        identity: info
            .identity
            .map(|i| i.as_str().to_string())
            .unwrap_or_default(),
        issuer: info.issuer.unwrap_or_default(),
    })
}

/// The DSSE envelope inside a bundle's JSON.
pub fn envelope_of(bundle: &serde_json::Value) -> QedResult<DsseEnvelope> {
    let env = bundle.get("dsseEnvelope").ok_or_else(|| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            "the Sigstore bundle holds no DSSE envelope",
        )
    })?;
    serde_json::from_value(env.clone()).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("the Sigstore bundle's DSSE envelope is malformed: {e}"),
        )
    })
}

/// The Rekor log index of the bundle's first transparency-log entry.
pub fn rekor_log_index(bundle: &serde_json::Value) -> Option<u64> {
    let idx = bundle
        .pointer("/verificationMaterial/tlogEntries/0/logIndex")?
        .clone();
    match idx {
        serde_json::Value::String(s) => s.parse().ok(),
        serde_json::Value::Number(n) => n.as_u64(),
        _ => None,
    }
}

/// What a successful bundle check established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSigstore {
    pub identity: String,
    pub issuer: String,
    /// The statement bytes the signature covers.
    pub payload: Vec<u8>,
}

/// Which trust root to check bundles against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustRootSource {
    /// Sigstore's TUF repository, falling back to the copy built into QEDseal.
    Production,
    /// Only the copy built into QEDseal (offline; may be stale).
    Embedded,
}

/// Check a Sigstore bundle cryptographically: the certificate chains to the
/// Sigstore root, its SCT and the Rekor inclusion verify, and the DSSE
/// signature covers the statement. It does not decide whether the identity is
/// trusted; the caller matches `identity` and `issuer` against its policy.
pub fn verify_bundle(
    bundle: &serde_json::Value,
    source: TrustRootSource,
) -> QedResult<VerifiedSigstore> {
    let invalid = |what: String| QedError::new(ErrorKind::SignatureInvalid, what);
    let parsed = Bundle::from_json(&bundle.to_string())
        .map_err(|e| invalid(format!("the Sigstore bundle is malformed: {e}")))?;
    let envelope = envelope_of(bundle)?;
    let payload = dsse::decode_payload(&envelope)?;
    let statement: serde_json::Value = serde_json::from_slice(&payload)
        .map_err(|e| invalid(format!("the signed payload is not JSON: {e}")))?;
    // The artifact a DSSE bundle binds to is one of its statement's subjects.
    let (alg, hex_digest) = statement
        .get("subject")
        .and_then(|s| s.as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("digest")?.as_object())
        .flat_map(|d| d.iter())
        .find(|(k, _)| k.as_str() == "sha256")
        .and_then(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .ok_or_else(|| {
            invalid("the signed statement has no sha256 subject to bind the signature to".into())
        })?;
    let digest_bytes = hex::decode(&hex_digest)
        .map_err(|e| invalid(format!("subject digest {alg}:{hex_digest} is not hex: {e}")))?;
    let root = block_on(async move {
        Ok(match source {
            TrustRootSource::Production => TrustedRoot::production().await.ok(),
            TrustRootSource::Embedded => None,
        })
    })?;
    let root = match root {
        Some(r) => r,
        None => TrustedRoot::from_embedded(SigstoreInstance::PublicGood).map_err(|e| {
            QedError::new(
                ErrorKind::Internal,
                format!("the built-in Sigstore trust root cannot be read: {e}"),
            )
        })?,
    };
    let verifier = Verifier::new(&root).map_err(|e| {
        QedError::new(
            ErrorKind::Internal,
            format!("the Sigstore trust root is unusable: {e}"),
        )
    })?;
    let artifact = Artifact::from_digest(
        sigstore_verify::types::ArtifactDigest::new(
            sigstore_verify::types::HashAlgorithm::Sha2256,
            digest_bytes,
        )
        .map_err(|e| invalid(format!("subject digest: {e}")))?,
    );
    let result = verifier
        .verify(artifact, &parsed, &VerificationPolicy::any_identity())
        .map_err(|e| invalid(format!("the Sigstore signature does not verify: {e}")))?;
    Ok(VerifiedSigstore {
        identity: result
            .identity()
            .map(|i| i.as_str().to_string())
            .unwrap_or_default(),
        issuer: result.issuer().unwrap_or_default().to_string(),
        payload,
    })
}

/// Whether a certificate identity matches a trusted one. A trusted identity
/// without `@` matches that workflow at any ref (`<identity>@refs/...`).
pub fn identity_matches(trusted: &str, actual: &str) -> bool {
    actual == trusted
        || (!trusted.contains('@')
            && actual
                .strip_prefix(trusted)
                .is_some_and(|rest| rest.starts_with('@')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_matches_exact_and_any_ref() {
        let wf = "https://github.com/o/r/.github/workflows/qedseal.yml";
        assert!(identity_matches(wf, &format!("{wf}@refs/heads/main")));
        assert!(identity_matches(wf, &format!("{wf}@refs/pull/5/merge")));
        assert!(identity_matches(
            &format!("{wf}@refs/heads/main"),
            &format!("{wf}@refs/heads/main")
        ));
        assert!(!identity_matches(
            &format!("{wf}@refs/heads/main"),
            &format!("{wf}@refs/heads/evil")
        ));
        assert!(!identity_matches(wf, &format!("{wf}x@refs/heads/main")));
        assert!(!identity_matches(
            wf,
            "https://github.com/o/r/.github/workflows/other.yml@refs/heads/main"
        ));
    }

    #[test]
    fn log_index_from_string_or_number() {
        let s = serde_json::json!({"verificationMaterial": {"tlogEntries": [{"logIndex": "42"}]}});
        let n = serde_json::json!({"verificationMaterial": {"tlogEntries": [{"logIndex": 7}]}});
        assert_eq!(rekor_log_index(&s), Some(42));
        assert_eq!(rekor_log_index(&n), Some(7));
        assert_eq!(rekor_log_index(&serde_json::json!({})), None);
    }
}

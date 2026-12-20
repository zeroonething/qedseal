//! Shared receipt test vectors (site/test/vectors), checked by the Rust
//! verifier here and by the browser verifier in site/test/verify.test.ts.
//!
//! - `local` is a local-key receipt built deterministically below (fixed
//!   Ed25519 seed, fixed statement). `sigstore-ts` and `sigstore-py` are real
//!   keyless receipts from the public demo repos' CI, with the config and
//!   subject files at their commits.
//! - Every other vector is derived from those by one change, also below.
//!   `QEDSEAL_WRITE_VECTORS=1 cargo test --test vectors` rewrites them;
//!   otherwise the test fails if the files on disk drift from the generator.
//! - site/test/vectors/expected.json says, per vector, whether it is valid,
//!   the status of every check the browser reports, and the area the Rust
//!   verifier must fail in. The Rust side checks the same things as
//!   `qedseal verify --no-rerun` (receipt/verify.rs), in the same order, with the
//!   library's public functions; the private helpers there (trusted key and
//!   identity lookup, subject digests) are mirrored here because the subject
//!   commits are not in this repository.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::SigningKey;
use qedseal::core::config::{KeyRole, QedConfig, TrustedKey};
use qedseal::core::errors::{ErrorKind, QedError, QedResult};
use qedseal::core::types::{
    DSSE_PAYLOAD_TYPE, IN_TOTO_STATEMENT_TYPE, InTotoStatement, RECEIPT_MEDIA_TYPE,
    RECEIPT_PREDICATE_TYPE, ReceiptFile, SignerKind,
};
use qedseal::crypto::sigstore::{TrustRootSource, identity_matches, verify_bundle};
use qedseal::crypto::{dsse, keys, sigstore};
use qedseal::receipt::{read_receipt, sign_local, statement_unverified};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const COMMIT_SUBJECT: &str = "git+commit";

fn vectors_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../site/test/vectors")
}

fn sha256_hex(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

fn pretty(v: &impl serde::Serialize) -> Vec<u8> {
    (serde_json::to_string_pretty(v).unwrap() + "\n").into_bytes()
}

// ---------------------------------------------------------------------------
// The generator.
// ---------------------------------------------------------------------------

/// A vector as files: relative path -> bytes.
type Files = BTreeMap<String, Vec<u8>>;

const KEY_SEED: [u8; 32] = [0x51; 32];
const OTHER_KEY_SEED: [u8; 32] = [0x77; 32];
const LOCAL_HEAD: &str = "5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed";
const LOCAL_BASE: &str = "ba5eba5eba5eba5eba5eba5eba5eba5eba5eba5e";

const PRICING_TS: &str = "export function applyDiscount(price: number, percent: number): number {\n  const p = Math.min(Math.max(percent, 0), 100);\n  return Math.max(0, price - (price * p) / 100);\n}\n";
const PRICING_QED_TS: &str = "import fc from \"fast-check\";\nimport { applyDiscount } from \"./pricing.js\";\n\nexport const properties = {\n  \"never negative\": fc.property(fc.double({ min: 0, max: 1e6 }), fc.double(), (price, pct) => applyDiscount(price, pct) >= 0),\n};\n";

fn local_statement() -> InTotoStatement {
    serde_json::from_value(json!({
        "_type": IN_TOTO_STATEMENT_TYPE,
        "subject": [
            { "name": COMMIT_SUBJECT, "digest": { "gitCommit": LOCAL_HEAD } },
            { "name": "src/pricing.ts", "digest": { "sha256": sha256_hex(PRICING_TS.as_bytes()) } },
            { "name": "src/pricing.qed.ts", "digest": { "sha256": sha256_hex(PRICING_QED_TS.as_bytes()) } }
        ],
        "predicateType": RECEIPT_PREDICATE_TYPE,
        "predicate": {
            "qedsealVersion": "0.4.0",
            "createdAt": "2026-12-20T10:00:00Z",
            "result": {
                "adapter": "typescript",
                "base": LOCAL_BASE,
                "head": LOCAL_HEAD,
                "claims": [],
                "weakenings": [],
                "verdict": "accepted",
                "tools": [{ "name": "qedseal", "version": "0.4.0" }],
                "settings": { "seed": 42, "numRuns": 200, "mutationThreshold": 80, "stepTimeoutMs": 300000 }
            }
        }
    }))
    .unwrap()
}

fn local_config(key: &SigningKey) -> Vec<u8> {
    let vk = key.verifying_key();
    let mut config = QedConfig::typescript_default();
    config.trusted_keys.push(TrustedKey {
        keyid: keys::key_id(&vk),
        role: KeyRole::Receipt,
        public_key_pem: keys::public_key_pem(&vk).unwrap(),
        owner: Some("test vector".into()),
    });
    pretty(&config)
}

fn read_vector(name: &str) -> Files {
    fn walk(base: &Path, dir: &Path, out: &mut Files) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = Files::new();
    walk(
        &vectors_dir().join(name),
        &vectors_dir().join(name),
        &mut out,
    );
    out
}

/// Change one byte of the statement inside a receipt's envelope: the `6` of
/// `createdAt`'s year becomes `7`. The JSON stays valid and the subjects stay.
fn change_payload_byte(receipt: &mut Value) {
    let payload = B64
        .decode(receipt["envelope"]["payload"].as_str().unwrap())
        .unwrap();
    let marker = br#""createdAt":""#;
    let at = payload
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len()
        + 3;
    let mut changed = payload.clone();
    changed[at] = if changed[at] == b'7' { b'8' } else { b'7' };
    assert_eq!(
        changed.iter().zip(&payload).filter(|(a, b)| a != b).count(),
        1
    );
    receipt["envelope"]["payload"] = Value::String(B64.encode(changed));
}

fn generate() -> BTreeMap<String, Files> {
    let mut out = BTreeMap::new();
    let key = SigningKey::from_bytes(&KEY_SEED);
    let other = SigningKey::from_bytes(&OTHER_KEY_SEED);
    let statement = local_statement();

    let mut local = Files::new();
    local.insert(
        "receipt.json".into(),
        pretty(&sign_local(&statement, &key).unwrap()),
    );
    local.insert("config.json".into(), local_config(&key));
    local.insert("files/src/pricing.ts".into(), PRICING_TS.into());
    local.insert("files/src/pricing.qed.ts".into(), PRICING_QED_TS.into());

    let mut v = local.clone();
    let mut r: Value = serde_json::from_slice(&local["receipt.json"]).unwrap();
    change_payload_byte(&mut r);
    v.insert("receipt.json".into(), pretty(&r));
    out.insert("local-payload-byte".into(), v);

    let mut v = local.clone();
    v.insert(
        "receipt.json".into(),
        pretty(&sign_local(&statement, &other).unwrap()),
    );
    out.insert("local-other-key".into(), v);

    let mut v = local.clone();
    v.insert(
        "files/src/pricing.ts".into(),
        PRICING_TS.replace("Math.max(0,", "Math.max(-1,").into(),
    );
    out.insert("local-subject-differs".into(), v);
    out.insert("local".into(), local);

    // Derived from the real Sigstore receipt of qedseal-demo PR #4.
    let base = read_vector("sigstore-ts");
    let receipt: Value = serde_json::from_slice(&base["receipt.json"]).unwrap();

    let mut v = base.clone();
    let mut r = receipt.clone();
    change_payload_byte(&mut r);
    v.insert("receipt.json".into(), pretty(&r));
    out.insert("sigstore-payload-byte".into(), v);

    let mut v = base.clone();
    let mut c: Value = serde_json::from_slice(&base["config.json"]).unwrap();
    c["trustedIdentities"][0]["identity"] =
        json!("https://github.com/zeroonething/qedseal-demo/.github/workflows/other.yml");
    v.insert("config.json".into(), pretty(&c));
    out.insert("sigstore-identity-untrusted".into(), v);

    let mut v = base.clone();
    let mut f = base["files/src/pricing.ts"].clone();
    f.extend_from_slice(b"// changed after the receipt was signed\n");
    v.insert("files/src/pricing.ts".into(), f);
    out.insert("sigstore-subject-differs".into(), v);

    let mut v = base.clone();
    let mut r = receipt.clone();
    let h = &mut r["signer"]["sigstoreBundle"]["verificationMaterial"]["tlogEntries"][0]["inclusionProof"]
        ["hashes"][3];
    let mut bytes = B64.decode(h.as_str().unwrap()).unwrap();
    bytes[0] ^= 0x01;
    *h = Value::String(B64.encode(bytes));
    v.insert("receipt.json".into(), pretty(&r));
    out.insert("sigstore-rekor-proof".into(), v);
    out
}

#[test]
fn derived_vectors_match_the_generator() {
    let write = std::env::var_os("QEDSEAL_WRITE_VECTORS").is_some();
    for (name, files) in generate() {
        let dir = vectors_dir().join(&name);
        if write {
            let _ = std::fs::remove_dir_all(&dir);
            for (rel, bytes) in &files {
                let p = dir.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, bytes).unwrap();
            }
        }
        let on_disk = read_vector(&name);
        assert_eq!(
            on_disk.keys().collect::<Vec<_>>(),
            files.keys().collect::<Vec<_>>(),
            "{name}: files differ; QEDSEAL_WRITE_VECTORS=1 regenerates them"
        );
        for (rel, bytes) in &files {
            assert!(
                on_disk[rel] == *bytes,
                "{name}/{rel} differs from the generator; QEDSEAL_WRITE_VECTORS=1 regenerates it"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// The Rust verifier on the vectors.
// ---------------------------------------------------------------------------

struct Vector {
    dir: PathBuf,
    receipt: ReceiptFile,
    config: Option<String>,
}

impl Vector {
    fn load(name: &str) -> Vector {
        let dir = vectors_dir().join(name);
        Vector {
            receipt: read_receipt(&dir.join("receipt.json")).unwrap(),
            config: std::fs::read_to_string(dir.join("config.json")).ok(),
            dir,
        }
    }

    /// `git show <head>:<path>` for the vector: its files/ directory.
    fn show(&self, path: &str) -> Option<Vec<u8>> {
        assert!(!path.split('/').any(|p| p == ".." || p.is_empty()));
        std::fs::read(self.dir.join("files").join(path)).ok()
    }

    fn config(&self) -> Option<QedConfig> {
        serde_json::from_str(self.config.as_deref()?).ok()
    }
}

/// `trusted_receipt_key` in receipt/verify.rs, without --trust-key.
fn trusted_receipt_key(v: &Vector, keyid: &str) -> QedResult<String> {
    if let Some(config) = v.config()
        && let Some(k) = config.trusted(KeyRole::Receipt).find(|k| k.keyid == keyid)
    {
        return Ok(k.public_key_pem.clone());
    }
    Err(QedError::new(
        ErrorKind::UntrustedSigner,
        format!("the receipt is signed by {keyid}, which the config does not trust"),
    ))
}

/// `trusted_identity` in receipt/verify.rs, without --trust-identity.
fn identity_trusted(v: &Vector, identity: &str, issuer: &str) -> bool {
    v.config().is_some_and(|c| {
        c.trusted_identities.iter().any(|t| {
            t.role == KeyRole::Receipt
                && t.issuer == issuer
                && identity_matches(&t.identity, identity)
        })
    })
}

/// `verified_statement` + `check_subjects` in receipt/verify.rs, in that order.
fn rust_verify(v: &Vector) -> QedResult<()> {
    let receipt = &v.receipt;
    if receipt.envelope.payload_type != DSSE_PAYLOAD_TYPE {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            "unexpected payload type",
        ));
    }
    let claimed = statement_unverified(receipt)?;
    claimed
        .subject
        .iter()
        .find(|s| s.name == COMMIT_SUBJECT)
        .and_then(|s| s.digest.get("gitCommit"))
        .ok_or_else(|| QedError::new(ErrorKind::ReceiptInvalid, "no git+commit subject"))?;
    let payload = match receipt.signer.kind {
        SignerKind::LocalKey => {
            let pem = trusted_receipt_key(v, &receipt.signer.keyid)?;
            dsse::verify_envelope(&receipt.envelope, &pem)?
        }
        SignerKind::Sigstore => {
            let bundle =
                receipt.signer.sigstore_bundle.as_ref().ok_or_else(|| {
                    QedError::new(ErrorKind::ReceiptInvalid, "no Sigstore bundle")
                })?;
            let verified = verify_bundle(bundle, TrustRootSource::Embedded)?;
            if dsse::decode_payload(&receipt.envelope)? != verified.payload {
                return Err(QedError::new(
                    ErrorKind::SignatureInvalid,
                    "the receipt's envelope is not the statement its Sigstore bundle signed",
                ));
            }
            if receipt.signer.identity.as_deref() != Some(verified.identity.as_str())
                || receipt.signer.issuer.as_deref() != Some(verified.issuer.as_str())
            {
                return Err(QedError::new(
                    ErrorKind::SignatureInvalid,
                    "the receipt names another signer than its certificate",
                ));
            }
            if !identity_trusted(v, &verified.identity, &verified.issuer) {
                return Err(QedError::new(
                    ErrorKind::UntrustedSigner,
                    "the receipt is signed keylessly by an identity the config does not trust",
                ));
            }
            verified.payload
        }
    };
    let st: InTotoStatement = serde_json::from_slice(&payload)
        .map_err(|e| QedError::new(ErrorKind::ReceiptInvalid, format!("not a statement: {e}")))?;
    if st.type_ != IN_TOTO_STATEMENT_TYPE || st.predicate_type != RECEIPT_PREDICATE_TYPE {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            "not a QEDseal receipt statement",
        ));
    }
    check_subjects(v, &st)
}

fn check_subjects(v: &Vector, st: &InTotoStatement) -> QedResult<()> {
    let head = &st.predicate.result.head;
    let commit = st
        .subject
        .iter()
        .find(|s| s.name == COMMIT_SUBJECT)
        .and_then(|s| s.digest.get("gitCommit"));
    if commit != Some(head) {
        return Err(QedError::new(
            ErrorKind::DigestMismatch,
            "the commit subject does not match the run's head",
        ));
    }
    for s in st.subject.iter().filter(|s| s.name != COMMIT_SUBJECT) {
        let want = s.digest.get("sha256").ok_or_else(|| {
            QedError::new(
                ErrorKind::ReceiptInvalid,
                format!("subject {} has no sha256", s.name),
            )
        })?;
        if v.show(&s.name).map(|b| sha256_hex(&b)).as_deref() != Some(want.as_str()) {
            return Err(QedError::new(
                ErrorKind::DigestMismatch,
                format!("{} does not match the receipt's digest", s.name),
            ));
        }
    }
    Ok(())
}

/// Which browser check a Rust verifier error belongs to.
fn area(kind: SignerKind, e: &QedError) -> &'static str {
    let m = e.message.as_str();
    match e.kind {
        ErrorKind::ReceiptInvalid if m.contains("payload type") => "payload-type",
        ErrorKind::ReceiptInvalid => "statement",
        ErrorKind::DigestMismatch => "subjects",
        ErrorKind::UntrustedSigner if kind == SignerKind::Sigstore => "identity",
        ErrorKind::UntrustedSigner => "trusted-signer",
        ErrorKind::SignatureInvalid if m.contains("inclusion") || m.contains("checkpoint") => {
            "rekor-inclusion"
        }
        ErrorKind::SignatureInvalid if m.contains("certificate chain") || m.contains("expired") => {
            "certificate-chain"
        }
        ErrorKind::SignatureInvalid if m.contains("names another signer") => "identity",
        ErrorKind::SignatureInvalid => "signature",
        _ => "other",
    }
}

fn pass(ok: bool) -> &'static str {
    if ok { "pass" } else { "fail" }
}

/// Each browser check the Rust library can decide on its own, as pass/fail.
/// The Sigstore bundle's certificate chain, Rekor proof, SCT and signature are
/// decided together by `verify_bundle`, so they are reported together.
fn rust_checks(v: &Vector) -> BTreeMap<&'static str, &'static str> {
    let r = &v.receipt;
    let mut out = BTreeMap::new();
    out.insert(
        "payload-type",
        pass(r.media_type == RECEIPT_MEDIA_TYPE && r.envelope.payload_type == DSSE_PAYLOAD_TYPE),
    );
    let st = statement_unverified(r).ok().filter(|st| {
        st.type_ == IN_TOTO_STATEMENT_TYPE
            && st.predicate_type == RECEIPT_PREDICATE_TYPE
            && st.subject.iter().any(|s| s.name == COMMIT_SUBJECT)
    });
    out.insert("statement", pass(st.is_some()));
    out.insert(
        "subjects",
        match &st {
            Some(st) => pass(check_subjects(v, st).is_ok()),
            None => "not-checked",
        },
    );
    match r.signer.kind {
        SignerKind::LocalKey => {
            let embedded = r.signer.public_key_pem.as_deref().unwrap_or_default();
            let embedded_key = keys::verifying_key_from_pem(embedded).ok();
            out.insert(
                "signature",
                pass(
                    embedded_key.is_some_and(|k| keys::key_id(&k) == r.signer.keyid)
                        && dsse::verify_envelope(&r.envelope, embedded).is_ok(),
                ),
            );
            let trusted = v.config().and_then(|c| {
                c.trusted(KeyRole::Receipt)
                    .find(|k| k.keyid == r.signer.keyid)
                    .cloned()
            });
            out.insert(
                "trusted-signer",
                pass(trusted.is_some_and(|k| {
                    keys::verifying_key_from_pem(&k.public_key_pem).is_ok_and(|tk| {
                        keys::key_id(&tk) == r.signer.keyid && Some(tk) == embedded_key
                    })
                })),
            );
        }
        SignerKind::Sigstore => {
            let bundle = r.signer.sigstore_bundle.as_ref().unwrap();
            let bundle_env = sigstore::envelope_of(bundle).unwrap();
            let sigs = |e: &qedseal::core::types::DsseEnvelope| {
                e.signatures
                    .iter()
                    .map(|s| s.sig.clone())
                    .collect::<Vec<_>>()
            };
            let same_envelope = r.envelope.payload_type == bundle_env.payload_type
                && r.envelope.payload == bundle_env.payload
                && sigs(&r.envelope) == sigs(&bundle_env);
            out.insert("envelope-match", pass(same_envelope));
            // The certificate's identity, read without verifying anything.
            let parsed = sigstore_verify::types::Bundle::from_json(&bundle.to_string()).unwrap();
            let cert = sigstore::signature_from_bundle(&parsed).unwrap();
            out.insert(
                "identity",
                pass(
                    r.signer.identity.as_deref() == Some(cert.identity.as_str())
                        && r.signer.issuer.as_deref() == Some(cert.issuer.as_str())
                        && identity_trusted(v, &cert.identity, &cert.issuer),
                ),
            );
            match verify_bundle(bundle, TrustRootSource::Embedded) {
                Ok(verified) => {
                    out.insert("certificate-chain", "pass");
                    out.insert("rekor-inclusion", "pass");
                    // The bundle's signature covers its payload; the receipt's
                    // envelope carries that signature over the same payload.
                    out.insert(
                        "signature",
                        pass(
                            r.envelope.payload_type == bundle_env.payload_type
                                && dsse::decode_payload(&r.envelope).ok() == Some(verified.payload)
                                && sigs(&r.envelope)
                                    .iter()
                                    .any(|s| sigs(&bundle_env).contains(s)),
                        ),
                    );
                }
                Err(e) => {
                    out.insert(area(SignerKind::Sigstore, &e), "fail");
                }
            }
        }
    }
    out
}

#[test]
fn rust_verifier_agrees_with_expected() {
    let expected: Value =
        serde_json::from_slice(&std::fs::read(vectors_dir().join("expected.json")).unwrap())
            .unwrap();
    let vectors = expected["vectors"].as_object().unwrap();
    assert!(vectors.len() >= 10, "{}", vectors.len());
    for (name, want) in vectors {
        let v = Vector::load(name);
        let checks = want["checks"].as_object().unwrap();
        let valid = want["valid"].as_bool().unwrap();
        let result = rust_verify(&v);
        assert_eq!(
            result.is_ok(),
            valid,
            "{name}: Rust verifier said {result:?}"
        );
        if let Err(e) = &result {
            let a = area(v.receipt.signer.kind, e);
            assert_eq!(
                Some(a),
                want["rustArea"].as_str(),
                "{name}: Rust failed in {a} ({:?}: {})",
                e.kind,
                e.message
            );
            assert_eq!(checks[a], "fail", "{name}: the browser must fail {a} too");
        } else {
            assert!(want.get("rustArea").is_none(), "{name}");
        }
        for (id, status) in rust_checks(&v) {
            assert_eq!(
                checks.get(id).and_then(Value::as_str),
                Some(status),
                "{name}: check {id} is {status} in Rust"
            );
        }
        // Every failing browser check is one Rust decides too.
        let decided = rust_checks(&v);
        for (id, status) in checks {
            if status == "fail" {
                assert!(
                    decided.get(id.as_str()) == Some(&"fail"),
                    "{name}: browser fails {id}, Rust does not"
                );
            }
        }
    }
}

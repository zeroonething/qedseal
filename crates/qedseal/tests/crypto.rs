use qedseal::core::errors::ErrorKind;
use qedseal::crypto::dsse::{pae, sign_envelope, verify_envelope};
use qedseal::crypto::keys;

#[test]
fn pae_matches_the_dsse_spec_example() {
    // From the DSSE protocol document.
    assert_eq!(
        pae("http://example.com/HelloWorld", b"hello world"),
        b"DSSEv1 29 http://example.com/HelloWorld 11 hello world".to_vec()
    );
}

#[test]
fn receipt_key_is_created_once_and_reloaded() {
    let dir = tempfile::tempdir().unwrap();
    let a = keys::load_or_create_receipt_key(dir.path()).unwrap();
    let b = keys::load_or_create_receipt_key(dir.path()).unwrap();
    assert_eq!(a.to_bytes(), b.to_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join(keys::RECEIPT_KEY_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn key_ids_are_stable_and_prefixed() {
    let k = keys::generate().unwrap();
    let id = keys::key_id(&k.verifying_key());
    assert!(id.starts_with("ed25519:"));
    assert_eq!(id.len(), "ed25519:".len() + 16);
    let pem = keys::public_key_pem(&k.verifying_key()).unwrap();
    assert_eq!(
        keys::key_id(&keys::verifying_key_from_pem(&pem).unwrap()),
        id
    );
}

#[test]
fn approval_key_needs_its_passphrase() {
    let dir = tempfile::tempdir().unwrap();
    let k = keys::create_approval_key(dir.path(), "correct horse battery").unwrap();
    let text = std::fs::read_to_string(dir.path().join(keys::APPROVAL_KEY_FILE)).unwrap();
    assert!(
        text.contains("ENCRYPTED PRIVATE KEY"),
        "approval key must be stored encrypted"
    );
    let back = keys::load_approval_key(dir.path(), "correct horse battery").unwrap();
    assert_eq!(back.to_bytes(), k.to_bytes());
    assert_eq!(
        keys::load_approval_key(dir.path(), "wrong passphrase")
            .unwrap_err()
            .kind,
        ErrorKind::ApprovalFailed
    );
    assert_eq!(
        keys::create_approval_key(dir.path(), "another one!")
            .unwrap_err()
            .kind,
        ErrorKind::Usage,
        "never overwrites"
    );
    let short = tempfile::tempdir().unwrap();
    assert_eq!(
        keys::create_approval_key(short.path(), "short")
            .unwrap_err()
            .kind,
        ErrorKind::Usage
    );
}

#[test]
fn envelopes_verify_and_tampering_fails() {
    let k = keys::generate().unwrap();
    let pem = keys::public_key_pem(&k.verifying_key()).unwrap();
    let env = sign_envelope("application/vnd.in-toto+json", b"{\"a\":1}", &k);
    assert_eq!(verify_envelope(&env, &pem).unwrap(), b"{\"a\":1}".to_vec());

    let mut tampered = env.clone();
    tampered.payload = base64_of(b"{\"a\":2}");
    assert_eq!(
        verify_envelope(&tampered, &pem).unwrap_err().kind,
        ErrorKind::SignatureInvalid
    );

    let mut wrong_type = env.clone();
    wrong_type.payload_type = "text/plain".into();
    assert_eq!(
        verify_envelope(&wrong_type, &pem).unwrap_err().kind,
        ErrorKind::SignatureInvalid
    );

    let other = keys::generate().unwrap();
    let other_pem = keys::public_key_pem(&other.verifying_key()).unwrap();
    assert_eq!(
        verify_envelope(&env, &other_pem).unwrap_err().kind,
        ErrorKind::SignatureInvalid
    );
}

fn base64_of(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}

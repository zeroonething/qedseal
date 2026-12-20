//! `qedseal verify`: check that a receipt is signed by a trusted key, that its
//! subjects match the commit, and (by default) re-run every claim in a clean
//! checkout of that commit with the receipt's settings, comparing verdicts.

use super::build::COMMIT_SUBJECT;
use super::sign::read_receipt;
use crate::core::config::{CONFIG_FILE, KeyRole, QedConfig};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::exec::{run_process, tool_verdict};
use crate::core::syntax::sha256_hex;
use crate::core::types::{
    DSSE_PAYLOAD_TYPE, IN_TOTO_STATEMENT_TYPE, InTotoStatement, RECEIPT_PREDICATE_TYPE, RunResult,
    SignerKind, Verdict,
};
use crate::crypto::{dsse, keys, sigstore};
use crate::ladder::{RunOptions, run_ladder};
use crate::scope::git;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct VerifyOptions {
    /// Re-run the claims (default). False checks signature and digests only.
    pub rerun: bool,
    /// Extra trusted receipt keys (PEM file paths), besides the repo's config at the receipt's commit.
    pub trust_keys: Vec<PathBuf>,
    /// Link `<dir>/node_modules` and/or `<dir>/.venv` into the checkout instead of running the install command.
    pub deps_from: Option<PathBuf>,
    /// Extra trusted Sigstore identities (workflow URIs), besides the repo's config.
    pub trust_identities: Vec<String>,
    /// OIDC issuer for `trust_identities` (default: GitHub Actions).
    pub trust_issuer: Option<String>,
    /// Use the Sigstore trust root built into QEDseal instead of fetching it.
    pub offline_trust_root: bool,
    /// A contributor's receipt (e.g. sent with a fork pull request): check the
    /// signature against the key or certificate in the receipt itself, and
    /// report the signer as untrusted instead of refusing it.
    pub contributor: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    pub function: String,
    pub what: String,
    pub receipt: String,
    pub rerun: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub receipt: String,
    pub commit: String,
    pub signer: String,
    pub trusted_by: String,
    /// False only for a contributor's receipt whose signer this repository does not trust.
    #[serde(default = "yes")]
    pub signer_trusted: bool,
    pub signature: String,
    pub subjects_checked: usize,
    /// The verdict the receipt records for the change.
    pub receipt_verdict: Verdict,
    /// None when the re-run was skipped.
    pub rerun_verdict: Option<Verdict>,
    pub differences: Vec<Difference>,
    /// accepted: the receipt holds; refused: it does not; could-not-tell: the re-run did not finish.
    pub verdict: Verdict,
    pub summary: String,
}

fn yes() -> bool {
    true
}

/// Who a contributor's receipt is trusted by when the repository does not trust its signer.
pub const UNTRUSTED_CONTRIBUTOR: &str =
    "nobody: a contributor's signer, not trusted by this repository";

fn trusted_receipt_key(
    root: &Path,
    commit: &str,
    keyid: &str,
    opts: &VerifyOptions,
) -> QedResult<(String, String)> {
    for path in &opts.trust_keys {
        let pem = std::fs::read_to_string(path).map_err(|e| {
            QedError::new(
                ErrorKind::Usage,
                format!("cannot read --trust-key {}: {e}", path.display()),
            )
        })?;
        if keys::key_id(&keys::verifying_key_from_pem(&pem)?) == keyid {
            return Ok((pem, format!("--trust-key {}", path.display())));
        }
    }
    if let Some(text) = git::show(root, commit, CONFIG_FILE)?
        && let Ok(config) = serde_json::from_str::<QedConfig>(&text)
        && let Some(k) = config.trusted(KeyRole::Receipt).find(|k| k.keyid == keyid)
    {
        return Ok((
            k.public_key_pem.clone(),
            format!("{CONFIG_FILE} at {}", &commit[..12.min(commit.len())]),
        ));
    }
    Err(QedError::new(ErrorKind::UntrustedSigner, format!("the receipt is signed by {keyid}, which neither {CONFIG_FILE} at its commit nor --trust-key trusts"))
        .next("pass --trust-key <public-key.pem> if you trust this signer"))
}

/// Who trusts a Sigstore identity: --trust-identity or the config at the commit.
fn trusted_identity(
    root: &Path,
    commit: &str,
    identity: &str,
    issuer: &str,
    opts: &VerifyOptions,
) -> QedResult<String> {
    let flag_issuer = opts
        .trust_issuer
        .as_deref()
        .unwrap_or(sigstore::GITHUB_ACTIONS_ISSUER);
    if issuer == flag_issuer
        && let Some(t) = opts
            .trust_identities
            .iter()
            .find(|t| sigstore::identity_matches(t, identity))
    {
        return Ok(format!("--trust-identity {t}"));
    }
    if let Some(text) = git::show(root, commit, CONFIG_FILE)?
        && let Ok(config) = serde_json::from_str::<QedConfig>(&text)
        && config.trusted_identities.iter().any(|t| {
            t.role == KeyRole::Receipt
                && t.issuer == issuer
                && sigstore::identity_matches(&t.identity, identity)
        })
    {
        return Ok(format!(
            "{CONFIG_FILE} at {}",
            &commit[..12.min(commit.len())]
        ));
    }
    Err(QedError::new(
        ErrorKind::UntrustedSigner,
        format!("the receipt is signed keylessly by {identity} (issuer {issuer}), which neither {CONFIG_FILE} at its commit nor --trust-identity trusts"),
    )
    .next(format!("pass --trust-identity {} if you trust this workflow", identity.split('@').next().unwrap_or(identity))))
}

/// Check a Sigstore receipt's bundle and that the receipt shows what it signed.
/// Returns the signed payload, the identity, and who trusts it.
fn verify_sigstore(
    root: &Path,
    commit: &str,
    receipt: &crate::core::types::ReceiptFile,
    opts: &VerifyOptions,
) -> QedResult<(Vec<u8>, String, String)> {
    let bundle = receipt.signer.sigstore_bundle.as_ref().ok_or_else(|| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            "a sigstore receipt must carry its Sigstore bundle",
        )
    })?;
    let source = if opts.offline_trust_root {
        sigstore::TrustRootSource::Embedded
    } else {
        sigstore::TrustRootSource::Production
    };
    let v = sigstore::verify_bundle(bundle, source)?;
    if dsse::decode_payload(&receipt.envelope)? != v.payload {
        return Err(QedError::new(
            ErrorKind::SignatureInvalid,
            "the receipt's envelope is not the statement its Sigstore bundle signed",
        ));
    }
    if receipt.signer.identity.as_deref() != Some(v.identity.as_str())
        || receipt.signer.issuer.as_deref() != Some(v.issuer.as_str())
    {
        return Err(QedError::new(
            ErrorKind::SignatureInvalid,
            format!(
                "the receipt names signer {:?} but its certificate is for {} (issuer {})",
                receipt.signer.identity, v.identity, v.issuer
            ),
        ));
    }
    let trusted_by = match trusted_identity(root, commit, &v.identity, &v.issuer, opts) {
        Ok(t) => t,
        Err(e) if opts.contributor && e.kind == ErrorKind::UntrustedSigner => {
            UNTRUSTED_CONTRIBUTOR.to_string()
        }
        Err(e) => return Err(e),
    };
    Ok((v.payload, v.identity, trusted_by))
}

/// The public key a contributor's local-key receipt carries, after checking
/// that it is the key its keyid names.
fn contributor_key(receipt: &crate::core::types::ReceiptFile) -> QedResult<String> {
    let pem = receipt.signer.public_key_pem.clone().ok_or_else(|| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            "the contributor's receipt carries no public key",
        )
    })?;
    if keys::key_id(&keys::verifying_key_from_pem(&pem)?) != receipt.signer.keyid {
        return Err(QedError::new(
            ErrorKind::SignatureInvalid,
            "the receipt's public key is not the key its keyid names",
        ));
    }
    Ok(pem)
}

/// Check the signature and return the statement.
fn verified_statement(
    root: &Path,
    path: &Path,
    opts: &VerifyOptions,
) -> QedResult<(InTotoStatement, String, String)> {
    let receipt = read_receipt(path)?;
    if receipt.envelope.payload_type != DSSE_PAYLOAD_TYPE {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("unexpected payload type {}", receipt.envelope.payload_type),
        ));
    }
    // Which commit the receipt claims to be about, to find the keys that commit trusts.
    let claimed = super::sign::statement_unverified(&receipt)?;
    let commit = claimed
        .subject
        .iter()
        .find(|s| s.name == COMMIT_SUBJECT)
        .and_then(|s| s.digest.get("gitCommit"))
        .cloned()
        .ok_or_else(|| {
            QedError::new(
                ErrorKind::ReceiptInvalid,
                "the receipt has no git+commit subject",
            )
        })?;
    git::resolve_ref(root, &commit).map_err(|_| {
        QedError::new(
            ErrorKind::GitRefNotFound,
            format!("commit {commit} is not in this repository"),
        )
        .next("git fetch the branch that contains it, then verify again")
    })?;
    let (payload, signer, trusted_by) = match receipt.signer.kind {
        SignerKind::LocalKey => {
            let (pem, trusted_by) =
                match trusted_receipt_key(root, &commit, &receipt.signer.keyid, opts) {
                    Ok(t) => t,
                    Err(e) if opts.contributor && e.kind == ErrorKind::UntrustedSigner => (
                        contributor_key(&receipt)?,
                        UNTRUSTED_CONTRIBUTOR.to_string(),
                    ),
                    Err(e) => return Err(e),
                };
            (
                dsse::verify_envelope(&receipt.envelope, &pem)?,
                receipt.signer.keyid.clone(),
                trusted_by,
            )
        }
        SignerKind::Sigstore => verify_sigstore(root, &commit, &receipt, opts)?,
    };
    let statement: InTotoStatement = serde_json::from_slice(&payload).map_err(|e| {
        QedError::new(
            ErrorKind::ReceiptInvalid,
            format!("payload is not a statement: {e}"),
        )
    })?;
    if statement.type_ != IN_TOTO_STATEMENT_TYPE
        || statement.predicate_type != RECEIPT_PREDICATE_TYPE
    {
        return Err(QedError::new(
            ErrorKind::ReceiptInvalid,
            "not a QEDseal receipt statement",
        ));
    }
    Ok((statement, signer, trusted_by))
}

fn check_subjects(root: &Path, st: &InTotoStatement) -> QedResult<usize> {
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
    let mut n = 0;
    for s in st.subject.iter().filter(|s| s.name != COMMIT_SUBJECT) {
        let want = s.digest.get("sha256").ok_or_else(|| {
            QedError::new(
                ErrorKind::ReceiptInvalid,
                format!("subject {} has no sha256", s.name),
            )
        })?;
        let have = git::show(root, head, &s.name)?.map(|t| sha256_hex(t.as_bytes()));
        if have.as_deref() != Some(want.as_str()) {
            return Err(QedError::new(
                ErrorKind::DigestMismatch,
                format!(
                    "{} at {} does not match the receipt's digest",
                    s.name,
                    &head[..12.min(head.len())]
                ),
            )
            .at(&s.name, None));
        }
        n += 1;
    }
    Ok(n)
}

struct Checkout {
    repo: PathBuf,
    dir: tempfile::TempDir,
}

impl Checkout {
    fn path(&self) -> PathBuf {
        self.dir.path().join("checkout")
    }
}

impl Drop for Checkout {
    fn drop(&mut self) {
        let p = self.path();
        let _ = git::git(
            &self.repo,
            &["worktree", "remove", "--force", &p.display().to_string()],
        );
        let _ = git::git(&self.repo, &["worktree", "prune"]);
    }
}

fn clean_checkout(root: &Path, commit: &str) -> QedResult<Checkout> {
    let dir = tempfile::tempdir()?;
    let co = Checkout {
        repo: root.to_path_buf(),
        dir,
    };
    git::git(
        root,
        &[
            "worktree",
            "add",
            "--detach",
            "--quiet",
            &co.path().display().to_string(),
            commit,
        ],
    )?;
    Ok(co)
}

fn prepare_deps(
    checkout: &Path,
    config: &QedConfig,
    opts: &VerifyOptions,
    timeout: Duration,
) -> QedResult<Option<String>> {
    if let Some(dir) = &opts.deps_from {
        // Installed dependencies: node_modules (TypeScript), .venv (Python).
        let found: Vec<&str> = ["node_modules", ".venv"]
            .into_iter()
            .filter(|d| dir.join(d).exists())
            .collect();
        if found.is_empty() {
            return Err(QedError::new(
                ErrorKind::Usage,
                format!(
                    "--deps-from: {} holds neither node_modules nor .venv",
                    dir.display()
                ),
            ));
        }
        #[cfg(not(unix))]
        return Err(QedError::new(
            ErrorKind::Usage,
            "--deps-from needs a unix system",
        ));
        #[cfg(unix)]
        {
            for d in found {
                let src = std::fs::canonicalize(dir.join(d))?;
                std::os::unix::fs::symlink(&src, checkout.join(d))?;
            }
            return Ok(None);
        }
    }
    if config.verify.install_command.is_empty() {
        return Ok(None);
    }
    let r = run_process(&config.verify.install_command, checkout, timeout, &[], None);
    match tool_verdict(&r) {
        Verdict::Accepted => Ok(None),
        _ => Ok(Some(format!(
            "`{}` did not succeed in the clean checkout: {}",
            config.verify.install_command.join(" "),
            crate::core::exec::tail(&r.stderr, 5)
        ))),
    }
}

fn compare(receipt: &RunResult, rerun: &RunResult) -> Vec<Difference> {
    let mut diffs = Vec::new();
    let mut d = |function: &str, what: &str, a: String, b: String| {
        if a != b {
            diffs.push(Difference {
                function: function.to_string(),
                what: what.to_string(),
                receipt: a,
                rerun: b,
            });
        }
    };
    d(
        "*",
        "verdict",
        receipt.verdict.to_string(),
        rerun.verdict.to_string(),
    );
    let kinds = |r: &RunResult| {
        let mut k: Vec<String> = r
            .weakenings
            .iter()
            .map(|w| format!("{:?} {}:{}", w.kind, w.file, w.line))
            .collect();
        k.sort();
        k.join(", ")
    };
    d("*", "weakenings", kinds(receipt), kinds(rerun));
    let names = |r: &RunResult| {
        r.claims
            .iter()
            .map(|c| format!("{}#{}", c.function.file, c.function.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    d("*", "functions", names(receipt), names(rerun));
    for a in &receipt.claims {
        let Some(b) = rerun
            .claims
            .iter()
            .find(|b| b.function.file == a.function.file && b.function.name == a.function.name)
        else {
            continue;
        };
        let f = a.function.name.as_str();
        d(f, "verdict", a.verdict.to_string(), b.verdict.to_string());
        d(f, "tier", format!("{:?}", a.tier), format!("{:?}", b.tier));
        d(
            f,
            "spec label",
            a.spec_label.to_string(),
            b.spec_label.to_string(),
        );
        d(
            f,
            "source hash",
            a.function.source_hash.clone(),
            b.function.source_hash.clone(),
        );
        for sa in &a.steps {
            let sb = b
                .steps
                .iter()
                .find(|s| s.tier == sa.tier && s.step == sa.step);
            let what = format!("{} {}", sa.tier, sa.step);
            d(
                f,
                &what,
                sa.verdict.to_string(),
                sb.map_or("missing".into(), |s| s.verdict.to_string()),
            );
            for key in ["mutationScore", "propertiesFailed", "killed", "survived"] {
                if let Some(va) = sa.details.get(key) {
                    let vb = sb
                        .and_then(|s| s.details.get(key))
                        .map_or("missing".to_string(), |v| v.to_string());
                    d(f, &format!("{what} {key}"), va.to_string(), vb);
                }
            }
        }
    }
    diffs
}

/// Verify a receipt against the repository containing `cwd`.
pub fn verify_receipt(
    cwd: &Path,
    receipt_file: &Path,
    opts: &VerifyOptions,
) -> QedResult<VerifyReport> {
    let root = git::toplevel(cwd)?;
    let path = if receipt_file.is_absolute() {
        receipt_file.to_path_buf()
    } else {
        cwd.join(receipt_file)
    };
    let (st, signer, trusted_by) = verified_statement(&root, &path, opts)?;
    let subjects_checked = check_subjects(&root, &st)?;
    let recorded = &st.predicate.result;
    let mut report = VerifyReport {
        receipt: path.display().to_string(),
        commit: recorded.head.clone(),
        signer_trusted: trusted_by != UNTRUSTED_CONTRIBUTOR,
        signer,
        trusted_by,
        signature: "valid".into(),
        subjects_checked,
        receipt_verdict: recorded.verdict,
        rerun_verdict: None,
        differences: Vec::new(),
        verdict: Verdict::Accepted,
        summary: String::new(),
    };
    if !opts.rerun {
        report.summary = format!(
            "signature valid, {subjects_checked} subject digest(s) match; claims were not re-run"
        );
        return Ok(report);
    }
    let checkout = clean_checkout(&root, &recorded.head)?;
    let co = checkout.path();
    let config = crate::core::config::load_config(&co)?;
    if let Some(problem) = prepare_deps(
        &co,
        &config,
        opts,
        Duration::from_millis(recorded.settings.step_timeout_ms),
    )? {
        report.verdict = Verdict::CouldNotTell;
        report.summary = problem;
        return Ok(report);
    }
    let rerun = run_ladder(
        &co,
        &RunOptions {
            base: Some(recorded.base.clone()),
            worktree: false,
            step_timeout_ms: None,
            settings: Some(recorded.settings),
        },
    )?;
    report.rerun_verdict = Some(rerun.verdict);
    report.differences = compare(recorded, &rerun);
    let rerun_unknown = rerun
        .claims
        .iter()
        .flat_map(|c| &c.steps)
        .any(|s| s.verdict == Verdict::CouldNotTell)
        && !recorded
            .claims
            .iter()
            .flat_map(|c| &c.steps)
            .any(|s| s.verdict == Verdict::CouldNotTell);
    report.verdict = if !report.differences.is_empty() && !rerun_unknown {
        Verdict::Refused
    } else if rerun_unknown {
        Verdict::CouldNotTell
    } else {
        Verdict::Accepted
    };
    report.summary = match report.verdict {
        Verdict::Accepted => format!(
            "signature valid, {subjects_checked} subject digest(s) match, and a clean re-run gave the same verdicts ({})",
            rerun.verdict
        ),
        Verdict::Refused => format!(
            "the re-run disagrees with the receipt in {} place(s)",
            report.differences.len()
        ),
        _ => "some steps did not finish in the re-run, so the receipt could not be confirmed"
            .to_string(),
    };
    Ok(report)
}

//! Shared types. Every module speaks these; receipts and the adapter protocol
//! serialize them as camelCase JSON (see docs/adapter-protocol.md and
//! docs/receipt-format-v0.md).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Assurance tiers. T0-T2 run for every adapter; T4 runs where an adapter
/// offers it (the Python adapter, through CrossHair); T5 is a Dafny proof of a
/// model with T3 the differential test that ties it to the shipped function;
/// T6 is a reserved name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Tier {
    T0,
    T1,
    T2,
    T3,
    T4,
    T5,
    T6,
}

impl Tier {
    pub const ALL: [Tier; 7] = [
        Tier::T0,
        Tier::T1,
        Tier::T2,
        Tier::T3,
        Tier::T4,
        Tier::T5,
        Tier::T6,
    ];

    /// What a tier proves, in one line. Shown next to every claim.
    pub fn meaning(self) -> &'static str {
        match self {
            Tier::T0 => "types and lint pass",
            Tier::T1 => "existing tests pass",
            Tier::T2 => {
                "approved properties hold on generated inputs and kill mutants above the threshold"
            }
            Tier::T3 => "differential or fuzz testing against a reference",
            Tier::T4 => "bounded model checking or SMT checks",
            Tier::T5 => "a Dafny model is proven against the contract",
            Tier::T6 => "kernel-checked proof",
        }
    }
}

impl std::fmt::Display for Tier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

/// How much a human stands behind the spec a claim is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SpecLabel {
    S0,
    S1,
    S2,
    S3,
}

impl SpecLabel {
    pub fn meaning(self) -> &'static str {
        match self {
            SpecLabel::S0 => "no spec",
            SpecLabel::S1 => "spec written or changed without human approval",
            SpecLabel::S2 => "spec reviewed by a human, approval unsigned",
            SpecLabel::S3 => "spec approved and signed by a human",
        }
    }
}

impl std::fmt::Display for SpecLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

/// accepted: the check ran and passed.
/// refused: the check ran and found a problem.
/// could-not-tell: the check did not finish (timeout, crash, missing tool, limit).
/// skipped: the check did not apply (e.g. T2 without an approved spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Accepted,
    Refused,
    CouldNotTell,
    Skipped,
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Verdict::Accepted => "accepted",
            Verdict::Refused => "refused",
            Verdict::CouldNotTell => "could-not-tell",
            Verdict::Skipped => "skipped",
        })
    }
}

/// A function changed between base and head. Paths are repo-relative, POSIX.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionRef {
    pub file: String,
    pub name: String,
    /// 1-based, inclusive.
    pub start_line: u32,
    /// 1-based, inclusive.
    pub end_line: u32,
    /// sha256 (hex) of the function's source text at head.
    pub source_hash: String,
}

/// A command a verifier can re-run. `cwd` is repo-relative ("." = repo root).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCommand {
    pub argv: Vec<String>,
    pub cwd: String,
    pub timeout_ms: u64,
}

/// Step-specific values a re-check compares, e.g. `{"mutationScore": 85}`.
pub type Details = BTreeMap<String, serde_json::Value>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub tier: Tier,
    /// Stable step id, e.g. "tsc", "eslint", "tests", "properties", "mutation".
    pub step: String,
    pub verdict: Verdict,
    pub summary: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub details: Details,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<RunCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecRef {
    /// Repo-relative path of the spec file (`*.qed.ts` or `*.qed.py`).
    pub file: String,
    /// sha256 (hex) of the spec file content.
    pub hash: String,
    pub label: SpecLabel,
    /// Property names declared for this function.
    pub properties: Vec<String>,
    /// The spec opts this function in to the T4 check.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub t4: bool,
    /// The spec opts this function in to T5 (a Dafny model, proven and differential-tested).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub t5: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub function: FunctionRef,
    pub spec: Option<SpecRef>,
    /// Highest tier whose steps (and every lower tier's) were accepted; None if T0 was not.
    pub tier: Option<Tier>,
    pub spec_label: SpecLabel,
    pub verdict: Verdict,
    pub steps: Vec<StepResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WeakeningKind {
    TestFileDeleted,
    TestRemoved,
    TestSkipped,
    AssertionRemoved,
    AssertionLoosened,
    SpecDeleted,
    PropertyRemoved,
    PropertyChanged,
    RunCountLowered,
    TypeEscapeAdded,
    LintDisableAdded,
    MutationScoreLowered,
    /// An `assume`, axiom, `{:verify false}` or extern was added to a Dafny model.
    ProofEscapeAdded,
    /// qedseal.config.json changed in a way that weakens checks (new trusted
    /// approval key, lower threshold or run count, adapter swapped).
    ConfigWeakened,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeakeningFinding {
    pub kind: WeakeningKind,
    pub file: String,
    pub line: u32,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolVersion {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSettings {
    pub seed: u64,
    pub num_runs: u32,
    /// Minimum mutation score (0-100) for T2 to be accepted.
    pub mutation_threshold: u32,
    pub step_timeout_ms: u64,
}

impl Default for RunSettings {
    fn default() -> Self {
        RunSettings {
            seed: 42,
            num_runs: 200,
            mutation_threshold: 80,
            step_timeout_ms: 300_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub adapter: String,
    pub base: String,
    pub head: String,
    pub claims: Vec<Claim>,
    pub weakenings: Vec<WeakeningFinding>,
    pub verdict: Verdict,
    pub tools: Vec<ToolVersion>,
    pub settings: RunSettings,
}

// ---------------------------------------------------------------------------
// Receipt v0: an in-toto Statement in a DSSE envelope.
// ---------------------------------------------------------------------------

pub const IN_TOTO_STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v1";
pub const RECEIPT_PREDICATE_TYPE: &str = "https://qedseal.dev/receipt/v0";
pub const DSSE_PAYLOAD_TYPE: &str = "application/vnd.in-toto+json";
pub const RECEIPT_MEDIA_TYPE: &str = "application/vnd.qedseal.receipt.v0+json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InTotoSubject {
    pub name: String,
    pub digest: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptPredicate {
    pub qedseal_version: String,
    pub created_at: String,
    pub result: RunResult,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InTotoStatement {
    #[serde(rename = "_type")]
    pub type_: String,
    pub subject: Vec<InTotoSubject>,
    pub predicate_type: String,
    pub predicate: ReceiptPredicate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsseSignature {
    #[serde(default)]
    pub keyid: String,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DsseEnvelope {
    pub payload_type: String,
    /// base64 of the JSON statement bytes.
    pub payload: String,
    pub signatures: Vec<DsseSignature>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignerKind {
    LocalKey,
    Sigstore,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptSigner {
    pub kind: SignerKind,
    pub keyid: String,
    /// SPKI PEM of the Ed25519 public key (local-key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key_pem: Option<String>,
    /// Sigstore bundle JSON (sigstore).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sigstore_bundle: Option<serde_json::Value>,
    /// Certificate identity for sigstore signers, e.g. a GitHub workflow URI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// OIDC issuer of the certificate identity (sigstore).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
}

/// The file written to disk: `.qedseal/receipts/<head>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptFile {
    pub media_type: String,
    pub envelope: DsseEnvelope,
    pub signer: ReceiptSigner,
}

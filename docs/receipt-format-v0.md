# Receipt format v0

A receipt is a JSON file, normally at `.qedseal/receipts/<commit>.json`. It is a
signed [in-toto Statement](https://github.com/in-toto/attestation/blob/main/spec/v1/statement.md)
in a [DSSE envelope](https://github.com/secure-systems-lab/dsse/blob/master/envelope.md),
so tools that understand in-toto attestations can read it, and anyone can
re-check it with `qedseal verify`.

## The file

```json
{
  "mediaType": "application/vnd.qedseal.receipt.v0+json",
  "envelope": {
    "payloadType": "application/vnd.in-toto+json",
    "payload": "<base64 of the statement JSON>",
    "signatures": [{ "keyid": "ed25519:9f2c4a1b7d3e8f60", "sig": "<base64 Ed25519 signature>" }]
  },
  "signer": {
    "kind": "local-key",
    "keyid": "ed25519:9f2c4a1b7d3e8f60",
    "publicKeyPem": "-----BEGIN PUBLIC KEY-----\n...\n-----END PUBLIC KEY-----\n"
  }
}
```

- The signature is Ed25519 over the DSSE pre-authentication encoding
  `DSSEv1 <len(payloadType)> <payloadType> <len(payload)> <payload>`.
- `keyid` is `ed25519:` followed by the first 16 hex characters of the SHA-256
  of the public key's SPKI DER encoding.
- `signer.publicKeyPem` is a convenience. A verifier must decide on its own
  whether to trust the key (`qedseal verify` uses the receipt keys trusted by
  `qedseal.config.json` at the receipt's commit, plus `--trust-key`).
- `kind` is `local-key` or (since 0.2.0) `sigstore`.
- A `sigstore` signer carries `sigstoreBundle`, a Sigstore bundle v0.3 whose
  `dsseEnvelope` is the receipt's `envelope` (payload type
  `application/vnd.in-toto+json`, ECDSA P-256 signature from a short-lived
  Fulcio certificate) and whose `verificationMaterial` holds the certificate and
  the Rekor transparency-log entry with its inclusion proof. `identity` is the
  certificate's subject alternative name (for GitHub Actions, the workflow URI
  with its ref) and `issuer` the OIDC issuer. `keyid` is `sigstore:` followed by
  the first 16 hex characters of the SHA-256 of the certificate. A verifier trusts
  a `sigstore` receipt by its identity and issuer (`trustedIdentities` in
  `qedseal.config.json` at the receipt's commit, or `--trust-identity`), never by
  `keyid`. The statement must have at least one `sha256` subject, the artifact
  the Sigstore signature is bound to; every receipt has one per changed file.

## The statement

```json
{
  "_type": "https://in-toto.io/Statement/v1",
  "subject": [
    { "name": "git+commit", "digest": { "gitCommit": "<40-hex head commit>" } },
    { "name": "src/pricing.ts", "digest": { "sha256": "<hex>" } },
    { "name": "src/pricing.qed.ts", "digest": { "sha256": "<hex>" } }
  ],
  "predicateType": "https://qedseal.dev/receipt/v0",
  "predicate": {
    "qedsealVersion": "0.1.0",
    "createdAt": "2026-12-20T10:00:00Z",
    "result": { "...": "a RunResult, below" }
  }
}
```

Subjects are the head commit, then every file changed between base and head
that exists at head, with the SHA-256 of its content at that commit. Since
0.4.1, `qedseal.config.json` at head is always a subject too (it is the file that
says which signers to trust), so every receipt has a sha256 subject for a
Sigstore signature to bind to, even when nothing else changed. Since 0.5.0,
every Dafny model a T5 step used (the `model` in the `dafny` step's details)
is a subject too.

## The run result

```json
{
  "adapter": "typescript",
  "base": "<40-hex>",
  "head": "<40-hex>",
  "verdict": "accepted",
  "settings": { "seed": 42, "numRuns": 200, "mutationThreshold": 80, "stepTimeoutMs": 300000 },
  "tools": [{ "name": "qedseal", "version": "0.1.0" }, { "name": "typescript", "version": "6.0.3" }],
  "weakenings": [],
  "claims": [
    {
      "function": { "file": "src/pricing.ts", "name": "applyDiscount", "startLine": 12, "endLine": 20, "sourceHash": "<hex>" },
      "spec": { "file": "src/pricing.qed.ts", "hash": "<hex>", "label": "S3", "properties": ["never negative", "never above price"] },
      "tier": "T2",
      "specLabel": "S3",
      "verdict": "accepted",
      "steps": [
        { "tier": "T0", "step": "tsc", "verdict": "accepted", "summary": "...", "command": { "argv": ["node", "node_modules/typescript/bin/tsc", "--noEmit", "-p", "tsconfig.json"], "cwd": ".", "timeoutMs": 300000 } },
        { "tier": "T0", "step": "eslint", "verdict": "accepted", "summary": "..." },
        { "tier": "T1", "step": "tests", "verdict": "accepted", "summary": "..." },
        { "tier": "T2", "step": "properties", "verdict": "accepted", "summary": "...", "details": { "seed": 42, "numRuns": 200, "propertiesRun": 2, "propertiesFailed": 0 } },
        { "tier": "T2", "step": "mutation", "verdict": "accepted", "summary": "...", "details": { "mutationScore": 92.31, "killed": 12, "survived": 1, "threshold": 80 } }
      ]
    }
  ]
}
```

A claim whose spec opts in to the T4 check has `"t4": true` in its `spec`
and a T4 step after its T2 steps, for example
`{ "tier": "T4", "step": "crosshair", "verdict": "accepted", "details": { "propertiesChecked": 4, "propertiesConfirmed": 4, "perConditionTimeoutS": 30 } }`.
When the spec does not opt in, the field is left out, so 0.1.0 and 0.2.0
receipts read the same as before.

Field meanings follow [docs/trust-model.md](trust-model.md) and the adapter
protocol ([docs/adapter-protocol.md](adapter-protocol.md)). `verdict` values are
`accepted`, `refused`, `could-not-tell` and `skipped`. Weakening `kind` values
are `test-file-deleted`, `test-removed`, `test-skipped`, `assertion-removed`,
`assertion-loosened`, `spec-deleted`, `property-removed`, `property-changed`,
`run-count-lowered`, `type-escape-added`, `lint-disable-added`,
`mutation-score-lowered` and `config-weakened`.

Step summaries come from tool output and are passed through a redaction filter
for things that look like credentials before signing. Child tools never receive
secrets from the environment in the first place.

## Compatibility

v0 may change before QEDseal 1.0. A breaking change to this format gets a new
predicate type (`https://qedseal.dev/receipt/v1`), and `qedseal verify` will
keep reading v0 receipts.

# Public receipts: the `qedseal-receipts` branch

A repository publishes its receipts on an orphan branch of its own,
`qedseal-receipts`. There is no QEDseal server: the repository owns its data, and
anyone can read it from GitHub, look it up on the
[hosted viewer](hosted-viewer.md), or re-check it with
`qedseal verify --repo <owner>/<repo> <commit>`.

## Layout

```text
qedseal-receipts
├── index.json                  # every published receipt, newest first
└── receipts/
    └── <commit>.json           # the receipt file, byte for byte as signed
```

The branch shares no history with the code. Each publish is one commit by
`QEDseal <qedseal@users.noreply.github.com>` that adds or replaces one receipt and
rewrites `index.json`.

## index.json v0

Schema: [docs/schemas/receipt-index-v0.schema.json](schemas/receipt-index-v0.schema.json).

```json
{
  "schema": "https://qedseal.dev/receipt-index/v0",
  "updatedAt": "2026-12-20T12:00:00Z",
  "receipts": [
    {
      "commit": "<40-hex commit the receipt is about>",
      "path": "receipts/<commit>.json",
      "createdAt": "2026-12-20T11:58:02Z",
      "verdict": "accepted",
      "adapter": "typescript",
      "qedsealVersion": "0.4.0",
      "weakenings": 0,
      "claims": [{ "function": "src/pricing.ts#applyDiscount", "tier": "T2", "specLabel": "S3", "verdict": "accepted" }],
      "signer": { "kind": "sigstore", "keyid": "sigstore:…", "identity": "https://github.com/acme/shop/.github/workflows/qedseal.yml@refs/heads/main", "issuer": "https://token.actions.githubusercontent.com" }
    }
  ]
}
```

- One entry per commit. Publishing a receipt for a commit that is already listed
  replaces the entry and the file; it never adds a second one.
- The index is a convenience for listing. It is not evidence: a verifier reads
  the receipt itself and checks its signature, signer and digests. A wrong index
  can hide a receipt but cannot make one valid.

## Publishing

From the GitHub Action, set `publish: true` (see
[github-action.md](github-action.md#publishing-receipts)); it publishes only on
pushes to the default branch.

By hand:

```sh
qedseal publish                       # .qedseal/receipts/<HEAD>.json
qedseal publish path/to/receipt.json
git push origin qedseal-receipts
```

`qedseal publish` writes the branch with git plumbing: it never checks the branch
out and never touches the working tree or the current branch. It moves the
branch with a compare-and-swap, so a concurrent publish in the same clone fails
instead of losing a receipt; the action fetches, publishes again and retries
the push when another job pushed first.

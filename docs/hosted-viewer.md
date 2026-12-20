# The hosted viewer

https://zeroonething.github.io/qedseal/ shows any public repository's published
receipts. It is a static page on GitHub Pages: there is no QEDseal server, no
account and no upload. It reads the repository's own
[`qedseal-receipts` branch](receipt-registry.md) from GitHub and checks the
receipts in your browser.

## Look a repository up

- `https://zeroonething.github.io/qedseal/#/<owner>/<repo>` lists the receipts
  in the repository's `index.json`, newest first, with each one's verdict, every
  claim as a tier/spec pair such as `T2/S3`, the number of weakened-evidence
  findings and who signed it.
- `https://zeroonething.github.io/qedseal/#/<owner>/<repo>/<commit>` opens one
  receipt: the commit and its base, the adapter and tools, and for each changed
  function its claim, which tiers were run and which were not, and any weakened
  evidence.

A repository with no `qedseal-receipts` branch has published nothing; the page
says how to publish.

## What the browser checks

When a receipt opens, the page checks it and lists each check as passed, failed
or not checked:

| Check | What it means |
| --- | --- |
| payload type, statement | The receipt holds an in-toto statement with the QEDseal predicate. |
| signature | The DSSE signature covers the statement: Ed25519 for a local-key receipt, ECDSA P-256 from the Fulcio certificate for a Sigstore receipt. |
| trusted signer | A local-key receipt's key is a receipt key in `qedseal.config.json` at the receipt's commit. |
| certificate chain | The Fulcio certificate chains to the Sigstore public-good root built into the page, and was valid when Rekor logged the signature. |
| identity | The certificate's identity and issuer match `trustedIdentities` in `qedseal.config.json` at the receipt's commit, and the receipt names the same signer. |
| Rekor inclusion | The Rekor entry is in the log: its inclusion proof reaches the root of a checkpoint signed by Rekor's key, and the entry records this signature. |
| envelope match | The receipt's envelope is the one the Sigstore bundle signed. |
| subjects | The commit is the run's head, and every file digest matches the file at that commit on GitHub. |
| signed certificate timestamp | Not checked in the browser; `qedseal verify` checks it. |

Any failed check makes the page say **NOT VALID**. All passing means the receipt
is intact, signed by a signer the repository trusts at that commit, and about
those exact files.

It does **not** mean the claims were re-run. The browser cannot run your tests.
For that, run the command the page shows:

```sh
qedseal verify --repo <owner>/<repo> <commit>
```

It clones the repository (cached under `~/.qedseal/repos`), fetches the
receipt, checks everything above plus the certificate timestamp, re-runs every
claim in a clean checkout with the receipt's settings, and compares the
verdicts. `--no-rerun` stops after the signature and digests.

## Privacy and safety

The page loads only its own files. It connects only to
`raw.githubusercontent.com`, `api.github.com` and the Rekor API, which its
Content-Security-Policy enforces; it sends no cookies or tokens and has no
analytics or third-party scripts. Text from receipts is shown as text, never as
HTML. Because it uses no token, it can read public repositories only.

Browser support: WebCrypto Ed25519 is needed for local-key receipts (Chrome 137,
Firefox 129, Safari 17 or newer).

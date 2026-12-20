# The QEDseal GitHub Action

The action runs QEDseal on every pull request: it checks the functions the pull
request changed, signs a receipt, posts one comment with the result, and fails
the check when evidence was weakened or a claim was refused. Make the check
required and a pull request that weakens its evidence cannot be merged.

## Set it up

1. Set QEDseal up in the repository (see the README's quick start) and trust the
   workflow that will sign receipts:

   ```sh
   npx qedseal init --github          # adds the workflow identity to qedseal.config.json
   ```

   `--github` reads `owner/repo` from the `origin` remote (or pass
   `--github-repo owner/repo`) and trusts `.github/workflows/qedseal.yml` (or pass
   `--workflow <file>`). Commit `qedseal.config.json`.

2. Add `.github/workflows/qedseal.yml`:

   ```yaml
   name: qedseal

   on:
     pull_request:
     push:
       branches: [main]

   permissions:
     contents: read
     pull-requests: write # the QEDseal comment
     id-token: write # Sigstore keyless signing

   jobs:
     qedseal:
       runs-on: ubuntu-latest
       steps:
         - uses: actions/checkout@v6
           with:
             fetch-depth: 0 # QEDseal compares the change with its base
         - uses: actions/setup-node@v6
           with:
             node-version: 22
         - run: npm ci
         - uses: zeroonething/qedseal@v0
   ```

   `@v0` follows the latest 0.x release. If your organization requires actions
   pinned to a commit, pin the commit of a release tag instead, for example
   `zeroonething/qedseal@<commit of v0.2.0> # v0.2.0`.

3. Make it required: in the repository's branch protection (or ruleset) for
   `main`, require the status check `qedseal`.

The project's own dependencies, including `@qedseal/typescript`, come from your
`npm ci`. The action installs the `qedseal` CLI of its own version.

### Python projects

Set up Python and your dependencies instead of Node, for example

```yaml
      - uses: actions/setup-python@v6
        with:
          python-version: "3.13"
      - run: pip install -r requirements.txt
      - uses: zeroonething/qedseal@v0
```

When `qedseal.config.json` names the python adapter, the action installs
`qedseal-python[all]` of its own version into the interpreter the adapter
command runs (the job's Python, or your uv or Poetry environment), unless that
version is already there. The rest works the same as for TypeScript.

## What a pull request gets

- **A check** named after your job. It fails on the outcomes in `fail-on`.
- **One comment**, updated on every push instead of adding new ones. It starts
  with a badge such as `QEDseal: T2/S3 accepted` (the weakest tier and spec label
  among the claims, never better than the weakest), then a row per changed
  function with its tier, spec label and verdict, any evidence weakening with
  file and line, the signer, the Rekor entry, and how to re-check the receipt.
- **A job summary** with the same report.
- **An artifact** `qedseal-<job>-<attempt>` with the receipt and a SARIF 2.1.0
  report.

## Inputs

| Input | Default | What it does |
| --- | --- | --- |
| `working-directory` | `.` | Where to run, inside the repository. |
| `base` | the pull request's base commit | Base ref for change scoping. On a push, the config's `baseRef`. |
| `fail-on` | `weakened,refused` | Outcomes that fail the job: `weakened`, `refused`, `could-not-tell`, or `none`. A usage or setup error always fails. |
| `signing` | `auto` | `auto`, `sigstore` or `local`. See below. |
| `receipt-key` | | PKCS#8 PEM of a receipt key for local signing. Pass it from a secret. |
| `comment` | `true` | Post or update the pull request comment. |
| `version` | the action's version | The qedseal version to install. When it is not on npm yet, the action builds it from its own source with cargo. |
| `github-token` | `github.token` | The token used for the comment. |

Outputs: `verdict` (accepted, refused or could-not-tell), `receipt` (the
receipt's path in the repository, empty when not signed), and `badge-url`.

## Signing

With `signing: auto`:

- **Public repository with `id-token: write`:** Sigstore keyless. GitHub issues
  an OIDC token for the workflow, Fulcio issues a short-lived certificate for the
  workflow identity (for example
  `https://github.com/acme/shop/.github/workflows/qedseal.yml@refs/pull/7/merge`),
  the statement is signed as a DSSE envelope, and the signature is recorded in
  the public Rekor transparency log. No key to keep.
- **Private repository:** the local key from `receipt-key`, with no Rekor upload,
  because a Sigstore certificate and Rekor entry would publish the repository
  and workflow names. Put the private key in a secret and trust its public key in
  `qedseal.config.json`. Without `receipt-key` the job signs with a one-off key
  that nobody trusts, and the comment says so. Set `signing: sigstore` to use
  Sigstore in a private repository anyway.
- **Fork pull requests:** GitHub gives them no OIDC token and a read-only token,
  so the run is reported in the job summary, unsigned, and no comment is posted.

## Re-checking a receipt

Download the artifact, then in a clone of the repository:

```sh
npm ci                      # or your Python install, e.g. pip install -r requirements.txt
npx qedseal verify <commit>.json
```

For a Sigstore receipt, `qedseal verify` checks the certificate chain to the
Sigstore root, the certificate's SCT, the Rekor inclusion proof, the DSSE
signature, that the receipt shows exactly the statement the bundle signed, and
that the certificate's workflow is trusted by `qedseal.config.json` at the
receipt's commit (or by `--trust-identity <workflow URI>`). A trusted identity
without `@ref` matches that workflow on any branch or pull request. Then it
re-runs every claim in a clean checkout and compares the verdicts. The Sigstore
trust root is fetched through TUF; `--offline` uses the copy built into qedseal.

## Limits

- The check can only fail; making it required is your branch protection.
- Approving specs stays a human step in a terminal (`qedseal spec approve`). The
  action reads approvals, it never makes them, so unapproved specs show as `S1`
  and stop at T1.
- When Sigstore is down, signing fails and the comment says the run is unsigned;
  the job does not fail for that unless the run itself fails `fail-on`.
- Upload names: two QEDseal steps in one job would upload artifacts with the
  same name. Use one per job.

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
| `base` | the pull request's base commit | Base ref for change scoping. On a push, the commit before the push (since 0.4.1), so the run and a published receipt cover what the push changed; for a new branch, the config's `baseRef`. |
| `fail-on` | `weakened,refused` | Outcomes that fail the job: `weakened`, `refused`, `could-not-tell`, or `none`. A usage or setup error always fails. |
| `signing` | `auto` | `auto`, `sigstore` or `local`. See below. |
| `receipt-key` | | PKCS#8 PEM of a receipt key for local signing. Pass it from a secret. |
| `comment` | `true` | Post or update the pull request comment. |
| `publish` | `false` | Publish the signed receipt to the repository's `qedseal-receipts` branch on pushes to the default branch. Needs `contents: write`. See [Publishing receipts](#publishing-receipts). |
| `version` | the action's version | The qedseal version to install. When it is not on npm yet, the action builds it from its own source with cargo. |
| `dafny-version` | `4.11.0` | The Dafny version to install for T5 when the repository has a `*.qed.dfy` model. It is downloaded from the official release and cached, and skipped when there is no model. See [dafny.md](dafny.md). |
| `github-token` | `github.token` | The token used for the comment. |

Outputs: `verdict` (accepted, refused or could-not-tell), `receipt` (the
receipt's path in the repository, empty when not signed), `badge-url`, and
`published-url` (the hosted viewer link of a published receipt, empty when not
published).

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
  so the run is unsigned and reported in the job summary, and the comment comes
  from a separate workflow. See [Pull requests from forks](#pull-requests-from-forks).

## Publishing receipts

With `publish: true`, every signed receipt from a push to the default branch is
added to the repository's own `qedseal-receipts` branch with an index
([docs/receipt-registry.md](receipt-registry.md)). Anyone can then open it on the
[hosted viewer](hosted-viewer.md) at
`https://zeroonething.github.io/qedseal/#/<owner>/<repo>` and re-check it with
`qedseal verify --repo <owner>/<repo> <commit>`. Receipts from pull requests are
never published.

```yaml
on:
  pull_request:
  push:
    branches: [main]

jobs:
  qedseal:
    runs-on: ubuntu-latest
    permissions:
      contents: write # push the qedseal-receipts branch (default-branch pushes only)
      pull-requests: write
      id-token: write
    steps:
      - uses: actions/checkout@v6
        with:
          fetch-depth: 0
      - run: npm ci
      - uses: zeroonething/qedseal@v0
        with:
          publish: true
```

The push uses the credentials `actions/checkout` keeps; with
`persist-credentials: false` there is nothing to push with. Branch protection
that blocks pushes to `qedseal-receipts` stops publishing; the job summary says
so. When two jobs publish at once, the later one fetches the branch, publishes
again and retries.

## Pull requests from forks

A pull request from a fork runs with a read-only token and no OIDC token, and
its workflow comes from the fork. QEDseal never gives such a run a way to sign
for your repository. Instead:

1. **The contributor can send a receipt.** In their fork they run
   `qedseal run` and `qedseal receipt` (signed with their own local key, or with
   `--sign sigstore` and a browser login as themselves), commit
   `.qedseal/receipts/<commit>.json`, and push.
2. **The pull request's run checks it, unprivileged.** The action finds the
   receipt the pull request added and checks it with
   `qedseal verify --contributor`: the signature against the key or certificate in
   the receipt, every file digest, and a clean re-run of every claim. The signer
   is shown as the contributor, not as someone your repository trusts. If code
   changed after the receipt's commit, the receipt is reported as stale and not
   re-checked. The action also runs the ladder on the pull request as usual, and
   that run decides the check (`fail-on`).
3. **A separate workflow posts the comment.** The run uploads an artifact
   `qedseal-pr-bundle`. Add [docs/qedseal-comment.yml](qedseal-comment.yml) as
   `.github/workflows/qedseal-comment.yml` (set `workflows:` to your QEDseal
   workflow's name). It runs after the pull request's run, in your repository,
   with `pull-requests: write` and `actions: read` only. It checks out no code
   and runs nothing from the pull request: it takes the pull request number and
   head commit from GitHub's record of the run, refuses a bundle that names
   another, renders the comment from the bundle's data with every string
   escaped, and posts or updates the one QEDseal comment.

After merge, the push to your default branch runs QEDseal with your
repository's identity and, with `publish: true`, publishes the receipt.

What this does not protect against: the fork's run uses the fork's workflow
file, so a malicious fork can make its own run pass or write a misleading
bundle. The comment says the results come from an unsigned run. Keep GitHub's
"require approval for workflows from outside collaborators" on, and read the
change before approving its run.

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

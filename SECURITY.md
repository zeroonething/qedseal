# Security policy

## Supported versions

qedseal is pre-1.0. Only the latest release gets security fixes.

## Reporting a vulnerability

Please do not open a public issue for a security problem.

Report it privately through GitHub, from this repository's Security tab and then
Report a vulnerability, or at
<https://github.com/zeroonething/qedseal/security/advisories/new>.
The report stays private between you and the maintainer until an advisory is
published.

Include what the issue is, how to reproduce it (a command and an input is ideal),
and the output of `qedseal --version` and your OS.

You can expect an acknowledgement within 72 hours and an assessment within 7
days. You will be credited in the advisory and the release notes unless you
would rather not be named. This is a small project, so please allow reasonable
time for a fix before any public disclosure.

## What counts

QEDseal's job is to make claims about code that people can trust, so anything
that lets a claim be stronger than the evidence behind it is a security issue.

- A receipt that `qedseal verify` accepts although its claims, subjects or
  signature were changed, or although it was signed by a key the repository
  does not trust.
- A way for an agent (through MCP, the CLI without a terminal, or any file it
  can edit) to make a spec count as human-approved (S3) without the human's
  approval key and passphrase.
- A way to weaken tests, assertions, specs, thresholds or the config that the
  weakening detection misses, when it should catch that kind of change.
- A timeout, crash or limit that is reported as accepted or refused instead of
  could-not-tell.
- Secrets from the environment reaching a receipt, a log or a child tool.
- QEDseal or the TypeScript adapter sending data anywhere. Local-key mode makes
  no network requests.

A check that is simply weaker than you expected (a mutant that survives, a
property that misses a bug) is not a vulnerability, since tiers are honest
about what they prove. Please open a normal issue for those.

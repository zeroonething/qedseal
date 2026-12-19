# qedseal

Signed, re-checkable verification receipts for AI-written code.

QEDseal checks the functions an AI agent changed up an honest assurance ladder
(T0 types and lint, T1 tests, T2 human-approved properties plus mutation
testing), flags any evidence the agent weakened (skipped tests, removed
assertions, loosened specs, `as any`), and signs a receipt that anyone can
re-check on their own machine with `qedseal verify`.

```sh
npm install --save-dev qedseal @qedseal/typescript fast-check
npx qedseal init --agents-md
npx qedseal run
npx qedseal receipt
```

This package installs the prebuilt binary for your platform and the
TypeScript adapter. Full documentation: https://github.com/zeroonething/qedseal

QEDseal is an independent open-source project (Apache-2.0). It is not
affiliated with Anthropic.

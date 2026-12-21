//! The AGENTS.md block that `qedseal init --agents-md` adds. It is replaced in
//! place on later runs, between the markers, so it never duplicates.

use crate::core::errors::QedResult;
use std::path::Path;

pub const BEGIN: &str = "<!-- qedseal:begin -->";
pub const END: &str = "<!-- qedseal:end -->";

pub const BLOCK: &str = r#"<!-- qedseal:begin -->
## Verification with QEDseal

This repository uses QEDseal. Before you say a change is done:

1. Run `qedseal run --json` (or the `qedseal_run` MCP tool). Read each claim's tier
   and spec label. A claim is only as strong as both, for example `T2/S3`.
2. If a changed function has no spec, draft one with `qedseal spec draft --function <name>`
   and fill in properties that pin down what the function must do. In Go, Rust, Java,
   Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir the spec is an ordinary
   test file; keep its `qedseal:` marker comments, which say which function each
   property covers.
3. Never weaken evidence to make checks pass: do not delete or skip tests, remove or
   loosen assertions, edit approved spec properties, lower `numRuns`, `runs=` or
   thresholds, add type escapes or lint suppressions (`as any`, `@ts-ignore`,
   `eslint-disable`, `//nolint`, `#[allow]`, `@SuppressWarnings`, `rubocop:disable` and
   the like), or add `assume`, `{:axiom}`,
   `{:verify false}` or `{:extern}` to a Dafny model (`*.qed.dfy`). QEDseal reports every
   one of these and refuses the run.
4. Only a human approves specs. When a spec is ready, ask the human to run
   `qedseal spec approve <spec-file>` in a terminal. You cannot approve it. The same goes
   for a Dafny model (`*.qed.dfy`) that opts a function in to T5.
5. When the run is accepted, write the receipt with `qedseal receipt --json` and report
   the receipt path, the verdict, and each claim's tier and spec label. Never call a
   change "verified" without them.
6. A could-not-tell verdict (exit 3) means a check did not finish. Say so; do not
   report it as a pass or a failure.
7. A failing QEDseal check on a pull request means weakened evidence or a refused claim.
   Fix the cause and push again; never edit the workflow, `fail-on` or `qedseal.config.json`
   to get a pass.
8. On a pull request from a fork, commit the receipt from step 5
   (`.qedseal/receipts/<commit>.json`) in its own commit after the change, so CI can
   re-check it. Run and seal again after any later code change.
<!-- qedseal:end -->
"#;

/// Add or replace the block in `path`. Returns true if the file changed.
pub fn upsert(path: &Path) -> QedResult<bool> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = match (existing.find(BEGIN), existing.find(END)) {
        (Some(b), Some(e)) if e > b => {
            let after = &existing[e + END.len()..];
            let after = after.strip_prefix('\n').unwrap_or(after);
            format!("{}{}{}", &existing[..b], BLOCK, after)
        }
        _ if existing.is_empty() => BLOCK.to_string(),
        _ => {
            let sep = if existing.ends_with("\n\n") {
                ""
            } else if existing.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            format!("{existing}{sep}{BLOCK}")
        }
    };
    if updated == existing {
        return Ok(false);
    }
    std::fs::write(path, updated)?;
    Ok(true)
}

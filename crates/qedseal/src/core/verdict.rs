//! Verdict rules and exit codes. A limit or tool failure is never a refusal.

use super::types::{Claim, StepResult, Tier, Verdict, WeakeningFinding};

pub const EXIT_ACCEPTED: i32 = 0;
pub const EXIT_REFUSED: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_COULD_NOT_TELL: i32 = 3;

pub fn exit_code_for(verdict: Verdict) -> i32 {
    match verdict {
        Verdict::Accepted | Verdict::Skipped => EXIT_ACCEPTED,
        Verdict::Refused => EXIT_REFUSED,
        Verdict::CouldNotTell => EXIT_COULD_NOT_TELL,
    }
}

/// A definite refusal wins over could-not-tell (something is known to be
/// wrong); could-not-tell wins over accepted (something is unknown); skipped
/// changes nothing unless everything was skipped.
pub fn combine(verdicts: impl IntoIterator<Item = Verdict>) -> Verdict {
    let mut any = false;
    let mut relevant = false;
    let mut refused = false;
    let mut unknown = false;
    for v in verdicts {
        any = true;
        match v {
            Verdict::Skipped => {}
            Verdict::Refused => {
                relevant = true;
                refused = true;
            }
            Verdict::CouldNotTell => {
                relevant = true;
                unknown = true;
            }
            Verdict::Accepted => relevant = true,
        }
    }
    if !any {
        Verdict::Accepted
    } else if !relevant {
        Verdict::Skipped
    } else if refused {
        Verdict::Refused
    } else if unknown {
        Verdict::CouldNotTell
    } else {
        Verdict::Accepted
    }
}

/// Tiers from T3 up are checks an adapter may or may not offer (T3 has no
/// adapter yet). One with no steps at all is passed over, so a T4 check can
/// count above it; T0-T2 always run and must each pass.
fn optional(tier: Tier) -> bool {
    tier >= Tier::T3
}

/// The highest tier reached: at that tier and every one below, at least one
/// step was accepted and every other step was accepted or skipped (a skipped
/// step does not apply, such as lint with no linter configured). A tier with
/// only skipped steps stops the climb, and so does a T0-T2 tier with no steps;
/// an optional tier (T3 and up) with no steps is passed over.
pub fn highest_tier(steps: &[StepResult]) -> Option<Tier> {
    let mut reached = None;
    for tier in Tier::ALL {
        let mut at = steps.iter().filter(|s| s.tier == tier).peekable();
        if at.peek().is_none() {
            if optional(tier) {
                continue;
            }
            break;
        }
        let mut accepted = false;
        for s in at {
            match s.verdict {
                Verdict::Accepted => accepted = true,
                Verdict::Skipped => {}
                Verdict::Refused | Verdict::CouldNotTell => return reached,
            }
        }
        if !accepted {
            break;
        }
        reached = Some(tier);
    }
    reached
}

/// Tiers below `reached` that were passed over because nothing ran at them,
/// so a claim can say "T3 not run" beside a T4 label.
pub fn tiers_not_run(steps: &[StepResult], reached: Option<Tier>) -> Vec<Tier> {
    let Some(reached) = reached else {
        return Vec::new();
    };
    Tier::ALL
        .into_iter()
        .filter(|t| *t < reached && !steps.iter().any(|s| s.tier == *t))
        .collect()
}

pub fn claim_verdict(steps: &[StepResult]) -> Verdict {
    combine(steps.iter().map(|s| s.verdict))
}

pub fn overall_verdict(claims: &[Claim], weakenings: &[WeakeningFinding]) -> Verdict {
    if !weakenings.is_empty() {
        return Verdict::Refused;
    }
    match combine(claims.iter().map(|c| c.verdict)) {
        Verdict::Skipped => Verdict::Accepted,
        v => v,
    }
}

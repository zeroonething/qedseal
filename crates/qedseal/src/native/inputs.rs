//! Seeded argument generation and result judging for the T5 differential test
//! in built-in adapters. Every language gets the same inputs for the same seed:
//! QEDseal generates them here and writes them into a small harness in the
//! language, which calls the shipped function and the translated Dafny model
//! on each and prints both results.

use super::{Run, step};
use crate::core::exec::ExecResult;
use crate::core::types::{RunCommand, StepResult, Tier, Verdict};
use crate::spec::native::ArgType;
use serde_json::json;

/// SplitMix64: small, fast, and the same in every language.
pub struct SplitMix(u64);

impl SplitMix {
    pub fn new(seed: u64) -> Self {
        SplitMix(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        let span = (hi as i128 - lo as i128 + 1) as u128;
        (lo as i128 + (self.next_u64() as u128 % span) as i128) as i64
    }
}

/// A generated argument value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Int(i64),
    Bool(bool),
    Seq(Vec<i64>),
}

impl std::fmt::Display for Arg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Arg::Int(n) => write!(f, "{n}"),
            Arg::Bool(b) => write!(f, "{b}"),
            Arg::Seq(v) => {
                let items: Vec<String> = v.iter().map(|n| n.to_string()).collect();
                write!(f, "[{}]", items.join(", "))
            }
        }
    }
}

fn one(t: &ArgType, rng: &mut SplitMix, edge: Option<usize>) -> Arg {
    match t {
        ArgType::Int(lo, hi) => Arg::Int(match edge {
            Some(0) => *lo,
            Some(1) => *hi,
            Some(2) if *lo <= 0 && 0 <= *hi => 0,
            _ => rng.range(*lo, *hi),
        }),
        ArgType::Bool => Arg::Bool(match edge {
            Some(0) => false,
            Some(1) => true,
            _ => rng.next_u64() & 1 == 1,
        }),
        ArgType::SeqInt { lo, hi, max_len } => {
            let len = match edge {
                Some(0) => 0,
                _ => rng.range(0, *max_len as i64) as usize,
            };
            Arg::Seq((0..len).map(|_| rng.range(*lo, *hi)).collect())
        }
    }
}

/// `runs` argument tuples for `types` from `seed`: the corners first (every
/// argument at its low end, then its high end, then zero), then random ones.
pub fn cases(types: &[ArgType], seed: u64, runs: u32) -> Vec<Vec<Arg>> {
    let mut rng = SplitMix::new(seed);
    let mut out: Vec<Vec<Arg>> = Vec::new();
    for edge in 0..3 {
        let c: Vec<Arg> = types.iter().map(|t| one(t, &mut rng, Some(edge))).collect();
        if !out.contains(&c) && out.len() < runs as usize {
            out.push(c);
        }
    }
    while out.len() < runs as usize {
        out.push(types.iter().map(|t| one(t, &mut rng, None)).collect());
    }
    out
}

/// A harness prepared in a workspace, and the inputs it was written with.
pub struct HarnessRun {
    pub run: Run,
    pub cases: Vec<Vec<Arg>>,
    /// Where the harness writes its result lines, when not to stdout (test
    /// runners that capture output).
    pub output: Option<std::path::PathBuf>,
}

/// Canonical form of a printed value, so `[1 2 3]` and `[1, 2, 3]` compare equal.
pub fn canonical(v: &str) -> String {
    let t = v.trim();
    let inner = t
        .trim_start_matches(['[', '('])
        .trim_end_matches([']', ')'])
        .trim();
    let tokens: Vec<String> = inner
        .split([',', ' ', '\t'])
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches(['L', 'l']).to_lowercase())
        .collect();
    let joined = tokens.join(",");
    if t.starts_with('[') || t.starts_with('(') || tokens.len() > 1 {
        format!("[{joined}]")
    } else {
        joined
    }
}

fn render(args: &[Arg]) -> String {
    args.iter()
        .map(|a| a.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Judge a harness run. Lines `QEDSEAL\t<i>\tOK\t<shipped>\t<model>` compare
/// results; `QEDSEAL\t<i>\tEXC\t<message>` is an exception from the shipped
/// function; `QEDSEAL\t<i>\tSKIP` a case outside the model's precondition.
pub fn judge(
    function: &str,
    model_file: &str,
    h: &HarnessRun,
    r: &ExecResult,
    seed: u64,
    timeout_ms: u64,
) -> StepResult {
    let mut checked = 0usize;
    let mut skipped = 0usize;
    let s = |verdict: Verdict, summary: String| {
        let mut st = step(Tier::T3, "differential", verdict, summary);
        st.command = Some(RunCommand {
            argv: h.run.argv.clone(),
            cwd: h.run.cwd.clone(),
            timeout_ms,
        });
        st.duration_ms = Some(r.duration_ms);
        st.details.insert("model".into(), json!(model_file));
        st
    };
    if r.timed_out || r.spawn_error.is_some() {
        return s(
            Verdict::CouldNotTell,
            match &r.spawn_error {
                Some(e) => format!("the differential harness could not start: {e}"),
                None => "the differential harness did not finish in time".into(),
            },
        );
    }
    for line in r.stdout.lines() {
        let Some(rest) = line.strip_prefix("QEDSEAL\t") else {
            continue;
        };
        let parts: Vec<&str> = rest.splitn(4, '\t').collect();
        let Some(i) = parts.first().and_then(|p| p.parse::<usize>().ok()) else {
            continue;
        };
        let Some(args) = h.cases.get(i) else { continue };
        match parts.get(1).copied() {
            Some("OK") => {
                let (got, want) = (parts.get(2).unwrap_or(&""), parts.get(3).unwrap_or(&""));
                if canonical(got) != canonical(want) {
                    let mut st = s(
                        Verdict::Refused,
                        format!(
                            "{function}({}) returned {} but the proven model returns {} (seed {seed})",
                            render(args),
                            got.trim(),
                            want.trim()
                        ),
                    );
                    st.details
                        .insert("counterexample".into(), json!(render(args)));
                    st.details.insert("shipped".into(), json!(got.trim()));
                    st.details.insert("modelResult".into(), json!(want.trim()));
                    return st;
                }
                checked += 1;
            }
            Some("EXC") => {
                let msg = parts.get(2).unwrap_or(&"");
                let mut st = s(
                    Verdict::Refused,
                    format!(
                        "{function}({}) raised an error where the proven model returns a value: {} (seed {seed})",
                        render(args),
                        msg.trim()
                    ),
                );
                st.details
                    .insert("counterexample".into(), json!(render(args)));
                return st;
            }
            Some("SKIP") => skipped += 1,
            _ => {}
        }
    }
    if checked == 0 {
        return s(
            Verdict::CouldNotTell,
            format!(
                "the differential harness compared nothing (exit {}): {}",
                r.exit_code.unwrap_or(-1),
                super::output_tail(r, 12)
            ),
        );
    }
    if checked + skipped < h.cases.len() {
        return s(
            Verdict::CouldNotTell,
            format!(
                "the differential harness stopped after {} of {} inputs: {}",
                checked + skipped,
                h.cases.len(),
                super::output_tail(r, 8)
            ),
        );
    }
    let mut st = s(
        Verdict::Accepted,
        format!(
            "{function} matched the proven model on {checked} generated inputs (seed {seed}{})",
            if skipped > 0 {
                format!(", {skipped} outside the model's precondition")
            } else {
                String::new()
            }
        ),
    );
    st.details.insert("numRuns".into(), json!(checked));
    st.details
        .insert("outsidePrecondition".into(), json!(skipped));
    st
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_cases() {
        let t = [
            ArgType::Int(-5, 5),
            ArgType::Bool,
            ArgType::SeqInt {
                lo: 0,
                hi: 3,
                max_len: 3,
            },
        ];
        let a = cases(&t, 7, 50);
        assert_eq!(a, cases(&t, 7, 50));
        assert_ne!(a, cases(&t, 8, 50));
        assert_eq!(a.len(), 50);
        assert_eq!(a[0][0], Arg::Int(-5));
        assert_eq!(a[1][0], Arg::Int(5));
        assert_eq!(a[2][0], Arg::Int(0));
        for c in &a {
            let Arg::Int(n) = c[0] else { panic!() };
            assert!((-5..=5).contains(&n));
        }
    }

    #[test]
    fn canonical_values() {
        assert_eq!(canonical("[1 2 3]"), canonical("[1, 2, 3]"));
        assert_eq!(canonical(" 5 "), "5");
        assert_eq!(canonical("True"), "true");
        assert_eq!(canonical("5L"), "5");
        assert_eq!(canonical("[]"), "[]");
    }
}

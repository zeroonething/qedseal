//! QEDseal's own property runner, for languages without a property library
//! QEDseal relies on (PHP, Ruby, C, C++, Swift, Dart). A property is a plain
//! function in the spec that returns true when the property holds, false when
//! it fails, and nothing (null, nil, -1 in C) when the input is outside its
//! precondition. The marker names its input types:
//!
//! ```text
//! // qedseal: property clamp "within range" args=int(-100..100), int(0..100), int(-200..200)
//! function prop_within_range(int $lo, int $span, int $x): ?bool { ... }
//! ```
//!
//! QEDseal generates the inputs from the run's seed (the same ones in every
//! language) and writes a small harness that calls each property on each input
//! and prints `QEDPROP\t<k>\t<i>\tFAIL\t<input>` for the first failure (k is the
//! property's index among the function's properties, i the input's), or
//! `QEDPROP\t<k>\tVACUOUS` when every input was outside the precondition; it
//! exits 1 in both cases.

use super::inputs::{Arg, cases};
use super::short_name;
use crate::core::syntax::sha256_hex;
use crate::spec::native::NativeSpec;

/// One property and the inputs it runs on.
pub struct RunnerProp {
    pub name: String,
    /// The function in the spec that checks it.
    pub callable: String,
    pub cases: Vec<Vec<Arg>>,
}

/// The runner properties of `function` in a spec, with their inputs.
pub fn props(
    spec_src: &str,
    spec_file: &str,
    spec: &NativeSpec,
    function: &str,
    seed: u64,
    runs: u32,
) -> Result<Vec<RunnerProp>, String> {
    let found = crate::scope::functions_in(spec_src, spec_file).map_err(|e| e.message)?;
    let mut out = Vec::new();
    for b in spec.properties_of(short_name(function)) {
        let Some(args) = &b.args else {
            return Err(format!(
                "property \"{}\" in {spec_file} has no `args=<types>` on its marker, so QEDseal cannot generate its inputs",
                b.name
            ));
        };
        let callable = found
            .iter()
            .find(|f| f.start_line > b.line && f.start_line <= b.end_line.max(b.line + 1))
            .map(|f| f.name.clone())
            .ok_or_else(|| {
                format!(
                    "property \"{}\" in {spec_file} defines no function after its marker",
                    b.name
                )
            })?;
        // Each property gets its own stream, derived from the run seed.
        let salt = u64::from_str_radix(&sha256_hex(&b.name)[..15], 16).unwrap_or(0);
        out.push(RunnerProp {
            name: b.name.clone(),
            callable,
            cases: cases(args, seed ^ salt, runs),
        });
    }
    if out.is_empty() {
        return Err(format!("{spec_file} has no properties for {function}"));
    }
    Ok(out)
}

/// How a value is written in a language's source.
pub fn render(a: &Arg, seq: impl Fn(&[String]) -> String, int: impl Fn(i64) -> String) -> String {
    match a {
        Arg::Int(n) => int(*n),
        Arg::Bool(b) => b.to_string(),
        Arg::Seq(v) => seq(&v.iter().map(|n| int(*n)).collect::<Vec<_>>()),
    }
}

/// An input as shown in a failure line: `1, true, [2, 3]`.
pub fn shown(args: &[Arg]) -> String {
    args.iter()
        .map(|a| a.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The line a harness prints after its last check, unique to this run, so
/// shipped code that ends the process early cannot pass for a finished run.
pub fn done_line() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    format!("QEDPROP-DONE {}", hex::encode(b))
}

/// A failure line for the summary: the property's name and the input.
pub fn describe(output: &str, names: &[String]) -> Option<String> {
    for line in output.lines() {
        let Some(rest) = line.trim().strip_prefix("QEDPROP\t") else {
            continue;
        };
        let parts: Vec<&str> = rest.splitn(4, '\t').collect();
        let name = parts
            .first()
            .and_then(|k| k.parse::<usize>().ok())
            .and_then(|k| names.get(k))
            .cloned()
            .unwrap_or_default();
        return Some(match parts.get(1).copied() {
            Some("VACUOUS") => format!(
                "property \"{name}\" never ran: every generated input was outside its precondition"
            ),
            _ => format!(
                "property \"{name}\" failed on input ({})",
                parts.get(3).copied().unwrap_or("").trim()
            ),
        });
    }
    None
}

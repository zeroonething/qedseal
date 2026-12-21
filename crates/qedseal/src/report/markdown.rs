//! Markdown and JSON renderings of a run or a receipt, for a pull request
//! comment and a job summary. All of the comment's formatting lives here; the
//! GitHub Action only posts the file.
//!
//! Every claim is shown with its tier and spec label, and the summary badge
//! takes the weakest of each so it never overstates. The word "verified" is
//! never emitted: tool text that contains it is rewritten to "checked".

use crate::core::types::{
    Claim, ReceiptSigner, RunResult, SignerKind, Tier, Verdict, WeakeningKind,
};
use serde::Serialize;

/// First line of every Markdown report; the Action finds its sticky comment by it.
pub const MARKER: &str = "<!-- qedseal-report -->";

const SHIELDS: &str = "https://img.shields.io/badge";
const REKOR_SEARCH: &str = "https://search.sigstore.dev/?logIndex=";

/// A receipt being reported on: where it is and who signed it.
#[derive(Debug, Clone)]
pub struct ReceiptInfo {
    /// The receipt path as the user gave it, shown in the re-check command.
    pub path: String,
    pub signer: ReceiptSigner,
}

/// The JSON form of a report (`qedseal report --format json`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    pub verdict: Verdict,
    pub badge_label: String,
    pub badge_url: String,
    pub commit: String,
    pub base: String,
    pub claims: Vec<ClaimSummary>,
    /// How many evidence-weakening findings the run has.
    pub weakenings: usize,
    pub signer: Option<SignerSummary>,
    /// The receipt path, when the report is for a receipt.
    pub receipt: Option<String>,
    /// The command that checks the claims for real.
    pub recheck: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimSummary {
    pub function: String,
    pub file: String,
    pub line: u32,
    pub tier: Option<Tier>,
    pub spec_label: crate::core::types::SpecLabel,
    /// `T2/S3`, or `--/S0` when no tier was reached.
    pub label: String,
    pub verdict: Verdict,
    /// The first step that refused or could not tell, if any.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignerSummary {
    pub kind: SignerKind,
    pub keyid: String,
    pub identity: Option<String>,
    pub rekor_log_index: Option<String>,
    pub rekor_url: Option<String>,
    /// One line for people, e.g. `local key SHA256:...`.
    pub description: String,
}

/// Escape text for a shields.io static badge path: `-` and `_` are doubled,
/// then everything outside the URL-unreserved set is percent-encoded.
pub fn shields_escape(s: &str) -> String {
    let doubled = s.replace('-', "--").replace('_', "__");
    let mut out = String::with_capacity(doubled.len());
    for b in doubled.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn tier_text(t: Option<Tier>) -> String {
    t.map_or_else(|| "--".to_string(), |t| t.to_string())
}

/// `T2/S3`; a tier reached over a tier nothing ran at says so: `T4/S3 (T3 not run)`.
fn claim_label(c: &Claim) -> String {
    let gaps = crate::core::verdict::tiers_not_run(&c.steps, c.tier);
    let pair = format!("{}/{}", tier_text(c.tier), c.spec_label);
    if gaps.is_empty() {
        pair
    } else {
        let names: Vec<String> = gaps.iter().map(Tier::to_string).collect();
        format!("{pair} ({} not run)", names.join(", "))
    }
}

/// `<weakest tier>/<weakest spec label> <verdict>`, or `no claims <verdict>`.
pub fn badge_label(r: &RunResult) -> String {
    // `None` (no tier reached) orders below every tier, so `min` is honest.
    let tier = r.claims.iter().map(|c| c.tier).min();
    let spec = r.claims.iter().map(|c| c.spec_label).min();
    match (tier, spec) {
        (Some(t), Some(s)) => format!("{}/{} {}", tier_text(t), s, r.verdict),
        _ => format!("no claims {}", r.verdict),
    }
}

fn badge_color(v: Verdict) -> &'static str {
    match v {
        Verdict::Accepted => "brightgreen",
        Verdict::Refused => "red",
        Verdict::CouldNotTell => "yellow",
        Verdict::Skipped => "lightgrey",
    }
}

/// A shields.io badge URL for [`badge_label`], coloured by the run's verdict.
pub fn badge_url(r: &RunResult) -> String {
    format!(
        "{SHIELDS}/QEDseal-{}-{}",
        shields_escape(&badge_label(r)),
        badge_color(r.verdict)
    )
}

/// Rewrite every "verified" (any case, inside words too) to "checked" so tool
/// text never makes an unqualified claim in the report.
fn no_verified(s: &str) -> String {
    const WORD: &str = "verified";
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut rest = 0;
    for (i, _) in lower.match_indices(WORD) {
        out.push_str(&s[rest..i]);
        let first = s[i..].chars().next().unwrap_or('v');
        out.push_str(if first.is_ascii_uppercase() {
            "Checked"
        } else {
            "checked"
        });
        rest = i + WORD.len();
    }
    out.push_str(&s[rest..]);
    out
}

/// Text from tools or a pull request rendered as plain text: HTML is turned
/// into entities and Markdown punctuation is escaped, so nothing in it becomes
/// a link, an image, markup or formatting.
pub fn md_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '!' | '|' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            '\r' | '\n' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Prose for a table cell: one line, escaped, no "verified".
pub(crate) fn cell(s: &str) -> String {
    md_text(&no_verified(s))
}

/// An identifier in a code span inside a table cell. Code spans render their
/// content literally; backticks and pipes are the only way out of one.
pub(crate) fn code_cell(s: &str) -> String {
    format!(
        "`{}`",
        s.replace('`', "'")
            .replace('|', "\\|")
            .replace(['\r', '\n'], " ")
    )
}

/// Prose outside tables: one line, escaped, no "verified".
pub(crate) fn prose(s: &str) -> String {
    md_text(&no_verified(s))
}

/// A short form of a commit: 12 hex characters, keeping any suffix such as
/// `+worktree`.
fn short_ref(s: &str) -> String {
    let hex_len = s.bytes().take_while(u8::is_ascii_hexdigit).count();
    if hex_len >= 40 {
        format!("{}{}", &s[..12], &s[hex_len..])
    } else {
        s.to_string()
    }
}

fn claim_note(c: &Claim) -> Option<String> {
    c.steps
        .iter()
        .find(|s| matches!(s.verdict, Verdict::Refused | Verdict::CouldNotTell))
        .map(|s| format!("{} {} {}: {}", s.tier, s.step, s.verdict, s.summary))
}

fn weakening_id(kind: WeakeningKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "weakening".into())
}

/// The Rekor log index of a Sigstore bundle's first transparency-log entry.
fn rekor_log_index(signer: &ReceiptSigner) -> Option<String> {
    let v = signer
        .sigstore_bundle
        .as_ref()?
        .pointer("/verificationMaterial/tlogEntries/0/logIndex")?;
    match v {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn signer_summary(signer: &ReceiptSigner) -> SignerSummary {
    let rekor_log_index = match signer.kind {
        SignerKind::Sigstore => rekor_log_index(signer),
        SignerKind::LocalKey => None,
    };
    let description = match signer.kind {
        SignerKind::LocalKey => format!("local key {}", signer.keyid),
        SignerKind::Sigstore => format!(
            "Sigstore keyless, identity {}",
            signer.identity.as_deref().unwrap_or("unknown")
        ),
    };
    SignerSummary {
        kind: signer.kind,
        keyid: signer.keyid.clone(),
        identity: signer.identity.clone(),
        rekor_url: rekor_log_index
            .as_ref()
            .map(|i| format!("{REKOR_SEARCH}{i}")),
        rekor_log_index,
        description,
    }
}

fn recheck(receipt: Option<&ReceiptInfo>) -> String {
    match receipt {
        Some(r) => format!("qedseal verify {}", r.path),
        None => "qedseal run && qedseal receipt".into(),
    }
}

/// The JSON summary of a run or a receipt.
pub fn summary(r: &RunResult, receipt: Option<&ReceiptInfo>) -> ReportSummary {
    ReportSummary {
        verdict: r.verdict,
        badge_label: badge_label(r),
        badge_url: badge_url(r),
        commit: r.head.clone(),
        base: r.base.clone(),
        claims: r
            .claims
            .iter()
            .map(|c| ClaimSummary {
                function: c.function.name.clone(),
                file: c.function.file.clone(),
                line: c.function.start_line,
                tier: c.tier,
                spec_label: c.spec_label,
                label: claim_label(c),
                verdict: c.verdict,
                note: claim_note(c).map(|n| no_verified(&n).replace(['\r', '\n'], " ")),
            })
            .collect(),
        weakenings: r.weakenings.len(),
        signer: receipt.map(|i| signer_summary(&i.signer)),
        receipt: receipt.map(|i| i.path.clone()),
        recheck: recheck(receipt),
    }
}

/// The claims table and the evidence weakening list.
pub(crate) fn claims_and_weakenings(r: &RunResult) -> String {
    let mut md = String::new();
    if r.claims.is_empty() {
        md.push_str("No changed functions were checked.\n\n");
    } else {
        md.push_str("| Function | Location | Tier/Spec | Verdict | Note |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for c in &r.claims {
            md.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                code_cell(&c.function.name),
                code_cell(&format!("{}:{}", c.function.file, c.function.start_line)),
                claim_label(c),
                c.verdict,
                claim_note(c).map(|n| cell(&n)).unwrap_or_default()
            ));
        }
        md.push('\n');
    }

    if !r.weakenings.is_empty() {
        md.push_str(&format!(
            "#### Evidence weakening ({})\n\n",
            r.weakenings.len()
        ));
        for w in &r.weakenings {
            md.push_str(&format!(
                "- `{}` at {}: {}\n",
                weakening_id(w.kind),
                code_cell(&format!("{}:{}", w.file, w.line)),
                prose(&w.message)
            ));
        }
        md.push('\n');
    }

    md
}

/// The Markdown report: sticky-comment marker, badge, heading, claims table,
/// evidence weakening, signer (receipts only) and a re-check footer.
pub fn to_markdown(r: &RunResult, receipt: Option<&ReceiptInfo>) -> String {
    let label = badge_label(r);
    let mut md = String::new();
    md.push_str(MARKER);
    md.push('\n');
    md.push_str(&format!("![QEDseal: {label}]({})\n\n", badge_url(r)));

    let mut heading = format!("### QEDseal {}: {label}", r.verdict);
    if !r.head.is_empty() {
        heading.push_str(&format!(" at {}", code_cell(&short_ref(&r.head))));
    }
    if !r.base.is_empty() {
        heading.push_str(&format!(" (base {})", code_cell(&short_ref(&r.base))));
    }
    md.push_str(&heading);
    md.push_str("\n\n");

    md.push_str(&claims_and_weakenings(r));

    if let Some(info) = receipt {
        let s = signer_summary(&info.signer);
        let who = match s.kind {
            SignerKind::LocalKey => format!("local key `{}`", s.keyid),
            SignerKind::Sigstore => format!(
                "Sigstore keyless, identity `{}`",
                s.identity.as_deref().unwrap_or("unknown")
            ),
        };
        md.push_str(&format!("**Signer:** {who}"));
        if let (Some(i), Some(url)) = (&s.rekor_log_index, &s.rekor_url) {
            md.push_str(&format!(" ([Rekor log entry {i}]({url}))"));
        }
        md.push_str("\n\n");
    }

    md.push_str("---\n");
    match receipt {
        Some(info) => md.push_str(&format!(
            "This comment only displays the receipt. To check its signature and re-run every claim: `qedseal verify {}`\n\n",
            info.path
        )),
        None => md.push_str(
            "This comment shows the last local run, which is not signed. To sign it: `qedseal run`, then `qedseal receipt`; anyone can then re-check the receipt with `qedseal verify <receipt>`.\n\n",
        ),
    }
    md.push_str(
        "<sub>Tiers: T0 types and lint pass, T1 existing tests pass, T2 approved properties hold and mutation score meets the threshold, T3 the shipped function matched a proven Dafny model on generated inputs, T4 a bounded symbolic check covered every path, T5 Dafny proved the model against its contract (the proof covers the model; T3 ties it to the code). A tier nothing ran at shows as not run. \
Spec labels: S0 no spec, S1 spec not approved by a human, S2 spec reviewed by a human (unsigned), S3 spec approved and signed by a human. \
`--` means not even T0 was reached.</sub>\n",
    );
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_verified_rewrites_every_case_and_inside_words() {
        assert_eq!(
            no_verified("Verified: 3 verified, 1 unverified, VERIFIED"),
            "Checked: 3 checked, 1 unchecked, Checked"
        );
        assert_eq!(no_verified("nothing to see"), "nothing to see");
    }

    #[test]
    fn cells_are_one_line_with_escaped_pipes() {
        assert_eq!(cell("a | b\nc"), "a \\| b c");
        assert_eq!(code_cell("x|y`z"), "`x\\|y'z`");
    }

    #[test]
    fn short_ref_keeps_suffixes_and_leaves_names_alone() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(short_ref(sha), "0123456789ab");
        assert_eq!(
            short_ref(&format!("{sha}+worktree")),
            "0123456789ab+worktree"
        );
        assert_eq!(short_ref("main"), "main");
    }

    #[test]
    fn shields_escape_encodes_non_ascii_bytes() {
        assert_eq!(shields_escape("é"), "%C3%A9");
        assert_eq!(shields_escape("a.b~c"), "a.b~c");
    }

    #[test]
    fn rekor_index_reads_strings_and_numbers_only() {
        let mut s = ReceiptSigner {
            kind: SignerKind::Sigstore,
            keyid: "k".into(),
            public_key_pem: None,
            sigstore_bundle: Some(serde_json::json!({
                "verificationMaterial": { "tlogEntries": [ { "logIndex": 9 } ] }
            })),
            identity: None,
            issuer: None,
        };
        assert_eq!(rekor_log_index(&s).as_deref(), Some("9"));
        s.sigstore_bundle = Some(serde_json::json!({
            "verificationMaterial": { "tlogEntries": [ { "logIndex": true } ] }
        }));
        assert_eq!(rekor_log_index(&s), None);
        s.sigstore_bundle = None;
        assert_eq!(rekor_log_index(&s), None);
    }

    #[test]
    fn local_key_signer_has_no_rekor_link() {
        let s = signer_summary(&ReceiptSigner {
            kind: SignerKind::LocalKey,
            keyid: "SHA256:x".into(),
            public_key_pem: None,
            sigstore_bundle: Some(serde_json::json!({
                "verificationMaterial": { "tlogEntries": [ { "logIndex": 9 } ] }
            })),
            identity: None,
            issuer: None,
        });
        assert_eq!(s.rekor_url, None);
        assert_eq!(s.description, "local key SHA256:x");
    }
}

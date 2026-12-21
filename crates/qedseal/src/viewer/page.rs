//! The receipt page. Every claim shows its tier and spec label together, with
//! what each means; the page never says a change is simply "verified".

use crate::core::types::{Claim, InTotoStatement, SpecLabel, Tier, Verdict};

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn verdict_class(v: Verdict) -> &'static str {
    match v {
        Verdict::Accepted => "ok",
        Verdict::Refused => "bad",
        Verdict::CouldNotTell => "unknown",
        Verdict::Skipped => "skip",
    }
}

fn verdict_words(v: Verdict) -> &'static str {
    match v {
        Verdict::Accepted => "accepted",
        Verdict::Refused => "refused",
        Verdict::CouldNotTell => "could not tell",
        Verdict::Skipped => "skipped",
    }
}

fn claim_html(c: &Claim) -> String {
    let tier = c.tier.map_or("none".to_string(), |t| t.to_string());
    let gaps = crate::core::verdict::tiers_not_run(&c.steps, c.tier);
    let tier_meaning = match (c.tier, gaps.is_empty()) {
        (None, _) => "not even T0 passed".to_string(),
        (Some(t), true) => t.meaning().to_string(),
        (Some(t), false) => {
            let names: Vec<String> = gaps.iter().map(Tier::to_string).collect();
            format!(
                "{} ({} not run: no adapter offers it)",
                t.meaning(),
                names.join(", ")
            )
        }
    };
    let mut steps = String::new();
    for s in &c.steps {
        let details = if s.details.is_empty() {
            String::new()
        } else {
            format!(
                "<div class=\"details\">{}</div>",
                s.details
                    .iter()
                    .map(|(k, v)| format!("{}: {}", esc(k), esc(&v.to_string())))
                    .collect::<Vec<_>>()
                    .join(" · ")
            )
        };
        steps.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td class=\"{}\">{}</td><td><pre>{}</pre>{}</td></tr>",
            s.tier,
            esc(&s.step),
            verdict_class(s.verdict),
            verdict_words(s.verdict),
            esc(&s.summary),
            details
        ));
    }
    let spec = match &c.spec {
        Some(s) => format!(
            "{} ({} propert{})",
            esc(&s.file),
            s.properties.len(),
            if s.properties.len() == 1 { "y" } else { "ies" }
        ),
        None => "no spec".to_string(),
    };
    format!(
        r#"<section class="claim">
  <h2><span class="pair {vc}">{tier}/{label}</span> {name} <small>{file}:{start}-{end}</small></h2>
  <p class="meaning"><b>{tier}</b>: {tier_meaning}. <b>{label}</b>: {label_meaning}. Claim {verdict}. Spec: {spec}.</p>
  <table><thead><tr><th>Tier</th><th>Step</th><th>Result</th><th>Summary</th></tr></thead><tbody>{steps}</tbody></table>
</section>"#,
        vc = verdict_class(c.verdict),
        tier = tier,
        label = c.spec_label,
        name = esc(&c.function.name),
        file = esc(&c.function.file),
        start = c.function.start_line,
        end = c.function.end_line,
        tier_meaning = tier_meaning,
        label_meaning = SpecLabel::meaning(c.spec_label),
        verdict = verdict_words(c.verdict),
        spec = spec,
        steps = steps,
    )
}

/// Render a receipt. `status` is a one-line signature/digest check result shown at the top.
pub fn render(
    receipt_name: &str,
    st: &InTotoStatement,
    signer: &str,
    status: &str,
    live: bool,
) -> String {
    let r = &st.predicate.result;
    let claims: String = r.claims.iter().map(claim_html).collect();
    let weakenings = if r.weakenings.is_empty() {
        "<p>No weakened evidence was found between base and head.</p>".to_string()
    } else {
        let items: String = r
            .weakenings
            .iter()
            .map(|w| {
                format!(
                    "<li><code>{}:{}</code> <b>{}</b> {}</li>",
                    esc(&w.file),
                    w.line,
                    esc(&format!("{:?}", w.kind)),
                    esc(&w.message)
                )
            })
            .collect();
        format!("<ul class=\"bad\">{items}</ul>")
    };
    let tools: String = r
        .tools
        .iter()
        .map(|t| format!("<li>{} {}</li>", esc(&t.name), esc(&t.version)))
        .collect();
    let recheck = if live {
        r#"<button id="recheck">Re-check now (re-runs every claim in a clean checkout)</button><pre id="recheck-out"></pre>
<script>
document.getElementById("recheck").onclick = async () => {
  const out = document.getElementById("recheck-out");
  out.textContent = "re-running…";
  const r = await fetch("/recheck", { method: "POST" });
  const j = await r.json();
  out.textContent = j.error ? (j.error.kind + ": " + j.error.message) : (j.verdict + ": " + j.summary + (j.differences.length ? "\n" + j.differences.map(d => d.function + " " + d.what + ": receipt " + d.receipt + " / re-run " + d.rerun).join("\n") : ""));
};
</script>"#
    } else {
        "<p>Re-check this receipt with <code>qedseal verify</code>.</p>"
    };
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>QEDseal receipt {short}</title>
<style>
  :root {{ color-scheme: light dark; --ok:#1a7f37; --bad:#cf222e; --unknown:#9a6700; --skip:#6e7781; }}
  body {{ font: 15px/1.5 system-ui, sans-serif; max-width: 70rem; margin: 2rem auto; padding: 0 1rem; }}
  h1 {{ font-size: 1.4rem; margin-bottom: .2rem; }}
  .meta {{ color: GrayText; margin-top: 0; }}
  .pair {{ font-family: ui-monospace, monospace; padding: .1rem .45rem; border-radius: .3rem; border: 1px solid currentColor; }}
  .ok {{ color: var(--ok); }} .bad {{ color: var(--bad); }} .unknown {{ color: var(--unknown); }} .skip {{ color: var(--skip); }}
  .claim {{ border-top: 1px solid #8884; padding-top: .5rem; margin-top: 1.2rem; }}
  .claim h2 {{ font-size: 1.1rem; }} .claim small {{ color: GrayText; font-weight: normal; }}
  table {{ border-collapse: collapse; width: 100%; }} th, td {{ text-align: left; padding: .25rem .5rem; vertical-align: top; border-bottom: 1px solid #8882; }}
  pre {{ margin: 0; white-space: pre-wrap; font-size: .85rem; }} .details {{ color: GrayText; font-size: .8rem; }}
  .legend {{ font-size: .85rem; color: GrayText; }}
</style>
</head>
<body>
<h1>QEDseal receipt <code>{short}</code></h1>
<p class="meta">{receipt} · commit <code>{head}</code> · base <code>{base}</code> · adapter {adapter} · created {created}</p>
<p><b>Overall:</b> <span class="{vc}">{verdict}</span>. <b>Signature:</b> {status} Signed by <code>{signer}</code>.</p>
<p class="legend">Each claim reads as tier/spec label. The tier says how far up the ladder the function got (T0 types and lint, T1 tests, T2 approved properties plus mutation testing, T3 the shipped function matched a proven Dafny model on generated inputs, T4 a bounded symbolic check that covered every path, T5 Dafny proved the model against its contract; the proof covers the model and T3 ties it to the code; a tier nothing ran at is shown as not run). The spec label says how much a human stands behind the spec (S0 none, S1 not approved, S2 reviewed, S3 approved and signed). A claim is never stronger than either half.</p>
{claims}
<h2>Weakened evidence</h2>
{weakenings}
<h2>Re-check</h2>
{recheck}
<h2>Tools</h2>
<ul>{tools}</ul>
<p class="legend">Settings: seed {seed}, {runs} runs per property, mutation threshold {threshold}%, step timeout {timeout} ms.</p>
</body>
</html>
"#,
        short = esc(&r.head[..12.min(r.head.len())]),
        receipt = esc(receipt_name),
        head = esc(&r.head),
        base = esc(&r.base),
        adapter = esc(&r.adapter),
        created = esc(&st.predicate.created_at),
        vc = verdict_class(r.verdict),
        verdict = verdict_words(r.verdict),
        status = esc(status),
        signer = esc(signer),
        claims = if claims.is_empty() {
            "<p>No functions changed.</p>".to_string()
        } else {
            claims
        },
        weakenings = weakenings,
        recheck = recheck,
        tools = tools,
        seed = r.settings.seed,
        runs = r.settings.num_runs,
        threshold = r.settings.mutation_threshold,
        timeout = r.settings.step_timeout_ms,
    )
}

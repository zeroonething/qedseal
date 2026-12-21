//! `qedseal mcp`: the QEDseal loop as MCP tools over stdio.
//!
//! There is deliberately no tool that approves a spec. The process also sets
//! `QEDSEAL_MCP=1`, so even a tool that reached the approval code would be
//! refused: approving is a human act in a terminal.

use crate::cli::init::{InitOptions, init_repo};
use crate::cli::receipt::write_for_last_run;
use crate::cli::scope::scope_repo;
use crate::cli::spec::{draft_spec, list_specs};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::types::{Tier, Verdict};
use crate::ladder::{RunOptions, run_ladder};
use crate::receipt::SignMode;
use crate::receipt::verify::{VerifyOptions, verify_receipt};
use crate::registry::fetch::fetch_receipt;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const INSTRUCTIONS: &str = "QEDseal checks AI-written code changes and signs a receipt of what was verified. \
Loop: qedseal_scope to see changed functions; qedseal_spec_list for their specs and labels; qedseal_spec_draft to add a spec for a function with none, then fill in properties in the spec file the draft names (fast-check in *.qed.ts, Hypothesis in *.qed.py, and in other languages an ordinary test file whose `qedseal: property <function> \"<name>\"` marker comments say which function each property covers); \
ask the human to approve the spec in a terminal (`qedseal spec approve <file>`) - you cannot approve specs; commit; qedseal_run; qedseal_explain for anything refused; qedseal_receipt; report each claim as tier/spec label (e.g. T2/S3). \
Never weaken tests, assertions, specs, thresholds or types to make a run pass: QEDseal detects it and refuses the run. A could-not-tell verdict means a check did not finish; report it as unknown, not as a pass.";

#[derive(Clone)]
pub struct QedMcp {
    root: PathBuf,
}

fn schema(props: Value, required: &[&str]) -> Arc<Map<String, Value>> {
    let v = json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false });
    Arc::new(v.as_object().cloned().unwrap_or_default())
}

fn base_prop() -> Value {
    json!({ "type": "string", "description": "Base git ref to compare against (default: baseRef in qedseal.config.json)." })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "qedseal_init",
            "Set up QEDseal in the repository: detect the project, write qedseal.config.json, create the machine receipt key. Optionally add the QEDseal block to AGENTS.md. Does not create the human approval key.",
            schema(
                json!({ "agentsMd": { "type": "boolean", "description": "Add or refresh the AGENTS.md block." }, "base": base_prop() }),
                &[],
            ),
        ),
        Tool::new(
            "qedseal_scope",
            "List the files and functions changed between the base ref and HEAD.",
            schema(json!({ "base": base_prop() }), &[]),
        ),
        Tool::new(
            "qedseal_spec_list",
            "For each changed function: its spec file, spec label (S0 none, S1 not approved, S2 reviewed, S3 approved and signed) and property names.",
            schema(json!({ "base": base_prop() }), &[]),
        ),
        Tool::new(
            "qedseal_spec_draft",
            "Add a draft spec entry for a changed function to its spec file (*.qed.ts with fast-check, *.qed.py with Hypothesis, or the language's own test file with qedseal marker comments for Go, Rust, Java, Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir). The draft fails on purpose until you write real properties; it stays S1 until a human approves it.",
            schema(
                json!({ "function": { "type": "string", "description": "Function name, e.g. applyDiscount or Cart.total." }, "file": { "type": "string", "description": "Source file defining it, if ambiguous." }, "base": base_prop(), "t5": { "type": "boolean", "description": "Also write a Dafny model placeholder (<source>.qed.dfy) for T5; a human approves the model like a spec." } }),
                &["function"],
            ),
        ),
        Tool::new(
            "qedseal_run",
            "Run the assurance ladder on the committed change: T0 types and lint, T1 tests, T2 approved properties plus mutation testing, T4 and T5 where an approved spec opts in (T5: a Dafny model proven and differential-tested against the function), and weakening detection. Returns per-function claims (tier and spec label) and the verdict: accepted, refused, or could-not-tell. Commit first; use worktree=true only for a quick check of uncommitted work.",
            schema(
                json!({ "base": base_prop(), "worktree": { "type": "boolean", "description": "Check uncommitted changes (cannot become a receipt)." } }),
                &[],
            ),
        ),
        Tool::new(
            "qedseal_explain",
            "Explain the last run: every step that was refused or could not tell, every weakening finding, and what to do next.",
            schema(json!({}), &[]),
        ),
        Tool::new(
            "qedseal_receipt",
            "Sign a receipt for the last run of the checked-out commit and write it to .qedseal/receipts/<commit>.json. Optionally write SARIF.",
            schema(
                json!({ "sarif": { "type": "string", "description": "Path for a SARIF 2.1.0 report." }, "sign": { "type": "string", "enum": ["auto", "local", "sigstore"], "description": "auto (default): Sigstore keyless when a CI OIDC token is available, else the local key." } }),
                &[],
            ),
        ),
        Tool::new(
            "qedseal_verify",
            "Verify a receipt: trusted signature, subject digests, and (unless rerun=false) a clean re-run of every claim that must give the same verdicts.",
            schema(
                json!({ "receipt": { "type": "string", "description": "Path to the receipt file." }, "rerun": { "type": "boolean", "description": "Re-run the claims (default true)." }, "depsFrom": { "type": "string", "description": "Directory whose node_modules to link into the clean checkout instead of installing." }, "trustIdentity": { "type": "string", "description": "A Sigstore workflow identity to trust besides qedseal.config.json." } }),
                &["receipt"],
            ),
        ),
        Tool::new(
            "qedseal_fetch_receipt",
            "Fetch a repository's published receipt from its qedseal-receipts branch (owner/repo on GitHub, or a git URL) and verify it: trusted signature and subject digests, plus a clean re-run when rerun=true. Report claims as tier/spec label.",
            schema(
                json!({ "repo": { "type": "string", "description": "owner/repo, or a git URL." }, "commit": { "type": "string", "description": "A published commit (7+ hex digits); default latest." }, "rerun": { "type": "boolean", "description": "Re-run the claims in a clean checkout (default false: signature and digests only)." } }),
                &["repo"],
            ),
        ),
    ]
}

fn arg_str(args: &Map<String, Value>, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_string)
}

fn arg_bool(args: &Map<String, Value>, key: &str) -> Option<bool> {
    args.get(key).and_then(Value::as_bool)
}

fn explain(root: &Path) -> QedResult<Value> {
    let text = std::fs::read_to_string(crate::ladder::last_run_path(root))
        .map_err(|_| QedError::new(ErrorKind::Usage, "there is no run yet").next("qedseal_run"))?;
    let r: crate::core::types::RunResult = serde_json::from_str(&text)?;
    let mut problems = Vec::new();
    for c in &r.claims {
        for s in &c.steps {
            let next = match (s.verdict, s.tier, s.step.as_str()) {
                (Verdict::Refused, Tier::T0, _) => "fix the type or lint errors in the summary",
                (Verdict::Refused, Tier::T1, _) => {
                    "fix the code so the existing tests pass; do not change the tests to fit the code"
                }
                (Verdict::Refused, Tier::T2, "properties") => {
                    "the counterexample shows an input where the code breaks the approved spec; fix the code"
                }
                (Verdict::Refused, Tier::T2, "mutation") => {
                    "mutants survived: the spec does not pin this behaviour down. Propose stronger properties and ask the human to re-approve the spec"
                }
                (Verdict::CouldNotTell, _, _) => {
                    "a check did not finish (timeout, crash or missing tool); fix the cause and run again. Do not report this as a pass"
                }
                (Verdict::Skipped, Tier::T2, _) => {
                    "no approved spec, so T2 did not run; draft a spec and ask the human to approve it"
                }
                _ => continue,
            };
            problems.push(json!({ "function": c.function.name, "file": c.function.file, "tier": s.tier, "step": s.step, "verdict": s.verdict, "summary": s.summary, "next": next }));
        }
    }
    for w in &r.weakenings {
        problems.push(json!({ "file": w.file, "line": w.line, "weakening": w.kind, "summary": w.message, "next": "restore the evidence that was weakened; weakening is refused, never accepted" }));
    }
    Ok(json!({ "verdict": r.verdict, "commit": r.head, "problems": problems }))
}

impl QedMcp {
    pub fn new(root: PathBuf) -> Self {
        QedMcp { root }
    }

    /// Run one tool synchronously. Public so it can be tested without a transport.
    pub fn call(&self, name: &str, args: &Map<String, Value>) -> QedResult<Value> {
        let root = &self.root;
        let base = arg_str(args, "base");
        match name {
            "qedseal_init" => Ok(serde_json::to_value(init_repo(
                root,
                &InitOptions {
                    base,
                    agents_md: arg_bool(args, "agentsMd").unwrap_or(false),
                    offer_approval_key: false,
                    ..Default::default()
                },
            )?)?),
            "qedseal_scope" => Ok(serde_json::to_value(scope_repo(
                root,
                base.as_deref(),
                "HEAD",
            )?)?),
            "qedseal_spec_list" => Ok(serde_json::to_value(list_specs(root, base.as_deref())?)?),
            "qedseal_spec_draft" => {
                let f = arg_str(args, "function")
                    .ok_or_else(|| QedError::new(ErrorKind::Usage, "function is required"))?;
                Ok(serde_json::to_value(draft_spec(
                    root,
                    &f,
                    arg_str(args, "file").as_deref(),
                    base.as_deref(),
                    arg_bool(args, "t5").unwrap_or(false),
                )?)?)
            }
            "qedseal_run" => Ok(serde_json::to_value(run_ladder(
                root,
                &RunOptions {
                    base,
                    worktree: arg_bool(args, "worktree").unwrap_or(false),
                    ..Default::default()
                },
            )?)?),
            "qedseal_explain" => explain(root),
            "qedseal_receipt" => {
                let sarif = arg_str(args, "sarif").map(PathBuf::from);
                let sign = match arg_str(args, "sign").as_deref() {
                    None | Some("auto") => SignMode::Auto,
                    Some("local") => SignMode::Local,
                    Some("sigstore") => SignMode::Sigstore,
                    Some(other) => {
                        return Err(QedError::new(
                            ErrorKind::Usage,
                            format!("sign must be auto, local or sigstore, not {other}"),
                        ));
                    }
                };
                Ok(serde_json::to_value(write_for_last_run(
                    root,
                    None,
                    sarif.as_deref(),
                    sign,
                )?)?)
            }
            "qedseal_verify" => {
                let receipt = arg_str(args, "receipt")
                    .ok_or_else(|| QedError::new(ErrorKind::Usage, "receipt is required"))?;
                let opts = VerifyOptions {
                    rerun: arg_bool(args, "rerun").unwrap_or(true),
                    trust_keys: Vec::new(),
                    deps_from: arg_str(args, "depsFrom").map(PathBuf::from),
                    trust_identities: arg_str(args, "trustIdentity").into_iter().collect(),
                    ..Default::default()
                };
                Ok(serde_json::to_value(verify_receipt(
                    root,
                    Path::new(&receipt),
                    &opts,
                )?)?)
            }
            "qedseal_fetch_receipt" => {
                let repo = arg_str(args, "repo")
                    .ok_or_else(|| QedError::new(ErrorKind::Usage, "repo is required"))?;
                let f = fetch_receipt(&repo, arg_str(args, "commit").as_deref())?;
                let report = verify_receipt(
                    &f.clone,
                    &f.receipt,
                    &VerifyOptions {
                        rerun: arg_bool(args, "rerun").unwrap_or(false),
                        ..Default::default()
                    },
                );
                Ok(json!({
                    "fetched": f,
                    "verify": match report {
                        Ok(r) => serde_json::to_value(r)?,
                        Err(e) => json!({ "error": e }),
                    },
                }))
            }
            "qedseal_spec_approve" | "qedseal_approve" => Err(QedError::new(
                ErrorKind::ApprovalRequiresTty,
                "spec approval is not available through MCP; a human approves specs in a terminal",
            )
            .next("ask the human to run: qedseal spec approve <spec-file>")),
            other => Err(QedError::new(
                ErrorKind::Usage,
                format!("unknown tool {other}"),
            )),
        }
    }
}

impl ServerHandler for QedMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::new("qedseal", crate::VERSION))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, rmcp::ErrorData> {
        Ok(ListToolsResult {
            tools: tools(),
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        let this = self.clone();
        let name = request.name.to_string();
        let args = request.arguments.unwrap_or_default();
        let outcome = tokio::task::spawn_blocking(move || this.call(&name, &args)).await;
        let result = match outcome {
            Ok(Ok(v)) => CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&v).unwrap_or_default(),
            )]),
            Ok(Err(e)) => CallToolResult::error(vec![ContentBlock::text(
                serde_json::to_string_pretty(&json!({ "error": e })).unwrap_or_default(),
            )]),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("internal: {e}"))]),
        };
        Ok(result.into())
    }
}

/// Serve over stdio until the client disconnects.
pub fn serve_stdio(root: PathBuf) -> QedResult<()> {
    // SAFETY: set before any threads are spawned; marks this process as the MCP server.
    unsafe { std::env::set_var("QEDSEAL_MCP", "1") };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| QedError::new(ErrorKind::Internal, format!("runtime: {e}")))?;
    rt.block_on(async move {
        let service = QedMcp::new(root)
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| QedError::new(ErrorKind::Internal, format!("mcp: {e}")))?;
        service
            .waiting()
            .await
            .map_err(|e| QedError::new(ErrorKind::Internal, format!("mcp: {e}")))?;
        Ok(())
    })
}

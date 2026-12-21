//! `qedseal doctor`: what QEDseal sees on this machine and in this repository.

use crate::adapter::AdapterClient;
use crate::core::config::{CONFIG_FILE, KeyRole, config_path, load_config};
use crate::core::errors::QedResult;
use crate::core::output::{Globals, emit};
use crate::core::types::ToolVersion;
use crate::crypto::keys;
use crate::scope::git;
use serde::Serialize;

#[derive(Debug, clap::Args)]
pub struct Args {}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub version: String,
    pub signing_mode: String,
    pub checks: Vec<Check>,
    pub tools: Vec<ToolVersion>,
}

fn check(checks: &mut Vec<Check>, name: &str, ok: bool, detail: impl Into<String>) {
    checks.push(Check {
        name: name.into(),
        ok,
        detail: detail.into(),
    });
}

pub fn doctor(cwd: &std::path::Path) -> DoctorReport {
    let mut checks = Vec::new();
    let mut tools = Vec::new();
    let git_version = git::git(cwd, &["--version"]).map(|s| s.trim().to_string());
    check(
        &mut checks,
        "git",
        git_version.is_ok(),
        git_version.unwrap_or_else(|e| e.message),
    );
    let root = git::toplevel(cwd);
    check(
        &mut checks,
        "repository",
        root.is_ok(),
        root.as_ref()
            .map(|r| r.display().to_string())
            .unwrap_or_else(|e| e.message.clone()),
    );
    let dir = keys::keys_dir();
    match &dir {
        Ok(d) => {
            let receipt = d.join(keys::RECEIPT_KEY_FILE).exists();
            check(
                &mut checks,
                "receipt key",
                receipt,
                if receipt {
                    format!("{}", d.join(keys::RECEIPT_KEY_FILE).display())
                } else {
                    "none yet; `qedseal init` creates it".into()
                },
            );
            let approval = keys::approval_key_exists(d);
            check(
                &mut checks,
                "approval key",
                approval,
                if approval {
                    "present (passphrase-protected)".to_string()
                } else {
                    "none; run `qedseal init` in a terminal to create one".into()
                },
            );
        }
        Err(e) => check(&mut checks, "keys", false, e.message.clone()),
    }
    if let Ok(root) = &root {
        if config_path(root).exists() {
            match load_config(root) {
                Ok(config) => {
                    check(
                        &mut checks,
                        CONFIG_FILE,
                        true,
                        format!("adapter {}, base {}", config.adapter.id, config.base_ref),
                    );
                    let approvals = config.trusted(KeyRole::Approval).count();
                    check(
                        &mut checks,
                        "trusted approval keys",
                        approvals > 0,
                        format!("{approvals}"),
                    );
                    // T5 needs Dafny wherever the repository has a model.
                    let models = git::git(root, &["ls-files", "*.qed.dfy"]).unwrap_or_default();
                    let models = models.lines().filter(|l| !l.trim().is_empty()).count();
                    if models > 0 {
                        let cfg = config.dafny();
                        match crate::ladder::dafny::version(root, &cfg) {
                            Some(v) => {
                                check(
                                    &mut checks,
                                    "dafny",
                                    true,
                                    format!("{v} for {models} T5 model(s)"),
                                );
                                tools.push(ToolVersion {
                                    name: "dafny".into(),
                                    version: v,
                                });
                            }
                            None => check(
                                &mut checks,
                                "dafny",
                                false,
                                format!(
                                    "`{}` did not run; {models} T5 model(s) need Dafny 4.11.0 (see docs/dafny.md)",
                                    cfg.command.join(" ")
                                ),
                            ),
                        }
                    }
                    if let Some(lang) = crate::core::syntax::Lang::from_id(&config.adapter.id)
                        .filter(|l| l.is_native())
                    {
                        match crate::native::missing_toolchain(lang, root, &config.adapter_config) {
                            None => check(
                                &mut checks,
                                "toolchain",
                                true,
                                format!("{} tools found", lang.name()),
                            ),
                            Some(why) => check(&mut checks, "toolchain", false, why),
                        }
                    }
                    match AdapterClient::spawn(root, &config) {
                        Ok(mut a) => {
                            match a.detect() {
                                Ok(d) => {
                                    check(&mut checks, "adapter", d.supported, d.reasons.join("; "))
                                }
                                Err(e) => check(&mut checks, "adapter", false, e.message),
                            }
                            if let Ok(mut v) = a.tool_versions() {
                                v.append(&mut tools);
                                tools = v;
                            }
                            a.shutdown();
                        }
                        Err(e) => check(
                            &mut checks,
                            "adapter",
                            false,
                            format!("{} ({})", e.message, e.next.unwrap_or_default()),
                        ),
                    }
                }
                Err(e) => check(&mut checks, CONFIG_FILE, false, e.message),
            }
        } else {
            check(
                &mut checks,
                CONFIG_FILE,
                false,
                "not found; run `qedseal init`",
            );
        }
    }
    DoctorReport {
        version: crate::VERSION.into(),
        signing_mode: if crate::crypto::sigstore::actions_oidc_available() {
            "auto: Sigstore keyless (CI OIDC token available)".into()
        } else {
            "auto: local Ed25519 key (no CI OIDC token)".into()
        },
        checks,
        tools,
    }
}

pub fn run(_args: Args, g: &Globals) -> QedResult<i32> {
    let report = doctor(&g.cwd);
    emit(g, &report, || {
        let mut s = format!(
            "qedseal {} (signing: {})",
            report.version, report.signing_mode
        );
        for c in &report.checks {
            s.push_str(&format!(
                "\n  [{}] {}: {}",
                if c.ok { "ok" } else { "--" },
                c.name,
                c.detail
            ));
        }
        for t in &report.tools {
            s.push_str(&format!("\n  tool {} {}", t.name, t.version));
        }
        s
    });
    Ok(0)
}

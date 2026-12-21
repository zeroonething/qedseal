//! `qedseal init`: detect the project through its adapter, write
//! `qedseal.config.json`, create the machine receipt key, offer the human
//! approval key in a terminal, and optionally add the AGENTS.md block.

use crate::adapter::AdapterClient;
use crate::agents_block;
use crate::core::config::{
    CONFIG_FILE, KeyRole, QedConfig, STATE_DIR, TrustedIdentity, TrustedKey, config_path,
    load_config, save_config,
};
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::{Globals, emit};
use crate::crypto::{keys, sigstore};
use crate::scope::git;
use serde::Serialize;
use std::io::IsTerminal;
use std::path::Path;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Base ref for change scoping (default: the repository's main branch).
    #[arg(long)]
    pub base: Option<String>,
    /// The adapter to set up (default: chosen from the project's files).
    #[arg(long, value_parser = ["typescript", "python", "go", "rust", "java", "kotlin", "csharp", "php", "ruby", "c", "cpp", "scala", "swift", "dart", "elixir"])]
    pub adapter: Option<String>,
    /// Adapter command to use instead of a shipped adapter, e.g. --adapter-command node --adapter-command my-adapter.js
    #[arg(long = "adapter-command", num_args = 1)]
    pub adapter_command: Vec<String>,
    /// Adapter id recorded in receipts (with --adapter-command).
    #[arg(long)]
    pub adapter_id: Option<String>,
    /// Add or refresh the QEDseal block in AGENTS.md.
    #[arg(long)]
    pub agents_md: bool,
    /// Do not offer to create the human approval key.
    #[arg(long)]
    pub no_approval_key: bool,
    /// Trust receipts the QEDseal GitHub Action signs keylessly in this repository's workflow.
    #[arg(long)]
    pub github: bool,
    /// The workflow file that runs the action (with --github).
    #[arg(long, default_value = "qedseal.yml")]
    pub workflow: String,
    /// owner/repo on GitHub (with --github; default: from the origin remote).
    #[arg(long)]
    pub github_repo: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct InitOptions {
    pub base: Option<String>,
    /// A shipped adapter to use (`typescript`, `python`) instead of detection.
    pub adapter: Option<String>,
    pub adapter_command: Vec<String>,
    pub adapter_id: Option<String>,
    pub agents_md: bool,
    /// Prompt for an approval key passphrase when none exists (terminal only).
    pub offer_approval_key: bool,
    /// Trust this GitHub workflow's Sigstore identity: (owner/repo or None for origin, workflow file).
    pub github: Option<(Option<String>, String)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitReport {
    pub root: String,
    pub config_file: String,
    pub created_config: bool,
    pub adapter: String,
    pub detected: Vec<String>,
    pub base_ref: String,
    pub receipt_key: String,
    pub approval_key: Option<String>,
    pub agents_md_updated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted_identity: Option<String>,
    pub next: Vec<String>,
}

fn default_base(root: &Path) -> String {
    if let Ok(s) = git::git(
        root,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    ) {
        let s = s.trim();
        if let Some(b) = s.strip_prefix("origin/") {
            return b.to_string();
        }
    }
    for b in ["main", "master", "develop"] {
        if git::resolve_ref(root, b).is_ok() {
            return b.to_string();
        }
    }
    "main".to_string()
}

fn trust(config: &mut QedConfig, role: KeyRole, pem: String, owner: &str) -> QedResult<String> {
    let vk = keys::verifying_key_from_pem(&pem)?;
    let keyid = keys::key_id(&vk);
    if !config
        .trusted_keys
        .iter()
        .any(|k| k.keyid == keyid && k.role == role)
    {
        config.trusted_keys.push(TrustedKey {
            keyid: keyid.clone(),
            role,
            public_key_pem: pem,
            owner: Some(owner.to_string()),
        });
    }
    Ok(keyid)
}

/// `owner/repo` from a GitHub remote URL (https or ssh).
pub fn github_repo_from_url(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    (parts.next().is_none() && !owner.is_empty() && !repo.is_empty())
        .then(|| format!("{owner}/{repo}"))
}

/// The Sigstore identity GitHub Actions gives a workflow, at any ref.
pub fn github_workflow_identity(repo: &str, workflow: &str) -> String {
    let file = workflow.rsplit('/').next().unwrap_or(workflow);
    format!("https://github.com/{repo}/.github/workflows/{file}")
}

fn trust_github(
    root: &Path,
    config: &mut QedConfig,
    repo: Option<&str>,
    workflow: &str,
) -> QedResult<String> {
    let repo = match repo {
        Some(r) => r.to_string(),
        None => {
            let url = git::git(root, &["remote", "get-url", "origin"]).unwrap_or_default();
            github_repo_from_url(&url).ok_or_else(|| {
                QedError::new(
                    ErrorKind::Usage,
                    "cannot tell the GitHub repository from the origin remote",
                )
                .next("qedseal init --github --github-repo <owner/repo>")
            })?
        }
    };
    let identity = github_workflow_identity(&repo, workflow);
    if !config.trusted_identities.iter().any(|t| {
        t.role == KeyRole::Receipt
            && t.identity == identity
            && t.issuer == sigstore::GITHUB_ACTIONS_ISSUER
    }) {
        config.trusted_identities.push(TrustedIdentity {
            role: KeyRole::Receipt,
            issuer: sigstore::GITHUB_ACTIONS_ISSUER.into(),
            identity: identity.clone(),
        });
    }
    Ok(identity)
}

fn owner_name() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "local".into())
}

/// Set up QEDseal in the repository containing `cwd`. Idempotent: an existing
/// config keeps its settings and keys; detection and keys are refreshed.
pub fn init_repo(cwd: &Path, opts: &InitOptions) -> QedResult<InitReport> {
    let root = git::toplevel(cwd)?;
    let existing = config_path(&root).exists();
    let mut config = if existing {
        load_config(&root)?
    } else {
        QedConfig::default_for(&root)
    };
    if let Some(id) = &opts.adapter {
        let chosen = QedConfig::for_adapter(id, &root).ok_or_else(|| {
            QedError::new(ErrorKind::Usage, format!("unknown adapter `{id}`"))
                .next("qedseal init --adapter typescript|python|go|rust|java|kotlin|csharp|php|ruby|c|cpp|scala|swift|dart|elixir")
        })?;
        if config.adapter.id != chosen.adapter.id {
            config.adapter = chosen.adapter;
            config.verify = chosen.verify;
            config.adapter_config = serde_json::json!({});
        }
    }
    if !opts.adapter_command.is_empty() {
        config.adapter.command = opts.adapter_command.clone();
        config.adapter.id = opts.adapter_id.clone().unwrap_or_else(|| "custom".into());
    }
    if let Some(b) = &opts.base {
        git::resolve_ref(&root, b)?;
        config.base_ref = b.clone();
    } else if !existing {
        config.base_ref = default_base(&root);
    }

    let mut adapter = AdapterClient::spawn(&root, &config)?;
    let detected = adapter.detect()?;
    adapter.shutdown();
    if !detected.supported {
        return Err(QedError::new(
            ErrorKind::UnsupportedProject,
            format!(
                "the {} adapter does not support this project: {}",
                config.adapter.id,
                detected.reasons.join("; ")
            ),
        )
        .next(
            "check the project, or point adapter.command in qedseal.config.json at another adapter",
        ));
    }
    // Suggestions fill in what the config does not already say.
    if let (Some(current), Some(suggested)) = (
        config.adapter_config.as_object().cloned(),
        detected.suggested.as_object(),
    ) {
        let mut merged = current;
        for (k, v) in suggested {
            merged.entry(k.clone()).or_insert_with(|| v.clone());
        }
        config.adapter_config = serde_json::Value::Object(merged);
    } else if config.adapter_config.is_null() {
        config.adapter_config = detected.suggested.clone();
    }

    let dir = keys::keys_dir()?;
    let receipt_key = keys::load_or_create_receipt_key(&dir)?;
    let owner = owner_name();
    let receipt_id = trust(
        &mut config,
        KeyRole::Receipt,
        keys::public_key_pem(&receipt_key.verifying_key())?,
        &owner,
    )?;

    let mut next = Vec::new();
    if !keys::approval_key_exists(&dir)
        && opts.offer_approval_key
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal()
    {
        eprintln!(
            "QEDseal needs a human approval key to sign specs you approve. Agents never see its passphrase."
        );
        let p1 = rpassword::prompt_password("New approval key passphrase (8+ characters): ")
            .map_err(|e| QedError::new(ErrorKind::ApprovalFailed, e.to_string()))?;
        let p2 = rpassword::prompt_password("Repeat passphrase: ")
            .map_err(|e| QedError::new(ErrorKind::ApprovalFailed, e.to_string()))?;
        if p1 != p2 {
            return Err(
                QedError::new(ErrorKind::Usage, "the passphrases do not match")
                    .next("qedseal init"),
            );
        }
        keys::create_approval_key(&dir, &p1)?;
    }
    let approval_id = match keys::approval_public_key_pem(&dir) {
        Some(pem) => Some(trust(&mut config, KeyRole::Approval, pem, &owner)?),
        None => {
            next.push("run `qedseal init` in a terminal to create the approval key a human uses to approve specs".to_string());
            None
        }
    };

    let trusted_identity = match &opts.github {
        Some((repo, workflow)) => {
            Some(trust_github(&root, &mut config, repo.as_deref(), workflow)?)
        }
        None => None,
    };

    save_config(&root, &config)?;
    if config.adapter.id == "csharp" && crate::native::ensure_spec_exclusion(&root)? {
        next.push(
            "commit Directory.Build.props: it now keeps *.qed.cs specs out of the shipped assemblies".to_string(),
        );
    }
    std::fs::create_dir_all(root.join(STATE_DIR))?;
    // Approvals and receipts are committed; the last-run cache is not.
    let state_ignore = root.join(STATE_DIR).join(".gitignore");
    if !state_ignore.exists() {
        std::fs::write(&state_ignore, "cache/\n")?;
    }
    let agents_md_updated = if opts.agents_md {
        agents_block::upsert(&root.join("AGENTS.md"))?
    } else {
        false
    };
    next.push(format!(
        "commit {CONFIG_FILE}, then run `qedseal run` after a change"
    ));
    Ok(InitReport {
        root: root.display().to_string(),
        config_file: CONFIG_FILE.to_string(),
        created_config: !existing,
        adapter: config.adapter.id.clone(),
        detected: detected.reasons,
        base_ref: config.base_ref.clone(),
        receipt_key: receipt_id,
        approval_key: approval_id,
        agents_md_updated,
        trusted_identity,
        next,
    })
}

pub fn run(args: Args, g: &Globals) -> QedResult<i32> {
    let opts = InitOptions {
        base: args.base,
        adapter: args.adapter,
        adapter_command: args.adapter_command,
        adapter_id: args.adapter_id,
        agents_md: args.agents_md,
        offer_approval_key: !args.no_approval_key,
        github: args.github.then_some((args.github_repo, args.workflow)),
    };
    let report = init_repo(&g.cwd, &opts)?;
    emit(g, &report, || {
        let mut s = format!(
            "{} {} in {}\nadapter: {} ({})\nbase ref: {}\nreceipt key: {}\napproval key: {}",
            if report.created_config {
                "created"
            } else {
                "updated"
            },
            report.config_file,
            report.root,
            report.adapter,
            report.detected.join("; "),
            report.base_ref,
            report.receipt_key,
            report
                .approval_key
                .as_deref()
                .unwrap_or("none on this machine"),
        );
        if let Some(id) = &report.trusted_identity {
            s.push_str(&format!("\ntrusted workflow: {id}"));
        }
        if report.agents_md_updated {
            s.push_str("\nAGENTS.md: QEDseal block added");
        }
        for n in &report.next {
            s.push_str(&format!("\nnext: {n}"));
        }
        s
    });
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_repo_from_remote_urls() {
        for url in [
            "https://github.com/acme/shop.git",
            "https://github.com/acme/shop",
            "git@github.com:acme/shop.git",
            "ssh://git@github.com/acme/shop.git\n",
        ] {
            assert_eq!(
                github_repo_from_url(url).as_deref(),
                Some("acme/shop"),
                "{url}"
            );
        }
        assert_eq!(
            github_repo_from_url("https://gitlab.com/acme/shop.git"),
            None
        );
        assert_eq!(github_repo_from_url("https://github.com/acme"), None);
    }

    #[test]
    fn workflow_identity_takes_the_file_name() {
        let want = "https://github.com/acme/shop/.github/workflows/qedseal.yml";
        assert_eq!(github_workflow_identity("acme/shop", "qedseal.yml"), want);
        assert_eq!(
            github_workflow_identity("acme/shop", ".github/workflows/qedseal.yml"),
            want
        );
    }

    #[test]
    fn trusting_a_workflow_twice_adds_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = QedConfig::typescript_default();
        let a = trust_github(dir.path(), &mut config, Some("acme/shop"), "qedseal.yml").unwrap();
        let b = trust_github(dir.path(), &mut config, Some("acme/shop"), "qedseal.yml").unwrap();
        assert_eq!(a, b);
        assert_eq!(config.trusted_identities.len(), 1);
        assert_eq!(
            config.trusted_identities[0].issuer,
            sigstore::GITHUB_ACTIONS_ISSUER
        );
    }
}

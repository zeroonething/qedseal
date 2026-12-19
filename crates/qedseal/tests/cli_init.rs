//! `qedseal init`, `scope` and `spec` through the real binary.

use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

/// A small TS repo with the workspace's node_modules linked in.
fn ts_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(d.join("package.json"), r#"{"name":"demo","type":"module","devDependencies":{"typescript":"6.0.3","vitest":"*","@qedseal/typescript":"0.1.0"}}"#).unwrap();
    std::fs::write(d.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"module":"NodeNext","moduleResolution":"NodeNext","noEmit":true},"include":["src"]}"#).unwrap();
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::write(
        d.join("src/m.ts"),
        "export function add(a: number, b: number): number {\n  return a + b;\n}\n",
    )
    .unwrap();
    std::fs::write(d.join(".gitignore"), "node_modules\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(repo_root().join("node_modules"), d.join("node_modules")).unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    dir
}

fn qedseal(dir: &Path, home: &Path) -> Command {
    let mut c = Command::cargo_bin("qedseal").unwrap();
    c.env("QEDSEAL_HOME", home)
        .env_remove("QEDSEAL_MCP")
        .arg("--json")
        .arg("-C")
        .arg(dir);
    c
}

fn json(out: &std::process::Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "not JSON ({e}): {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

#[test]
fn init_writes_config_trusts_the_receipt_key_and_is_idempotent() {
    let repo = ts_repo();
    let home = tempfile::tempdir().unwrap();
    let out = qedseal(repo.path(), home.path())
        .args(["init", "--agents-md"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = json(&out);
    assert_eq!(r["createdConfig"], true);
    assert_eq!(r["adapter"], "typescript");
    assert_eq!(r["baseRef"], "main");
    assert!(r["receiptKey"].as_str().unwrap().starts_with("ed25519:"));
    assert!(
        r["approvalKey"].is_null(),
        "no terminal, so no approval key is created"
    );
    assert!(r["next"].to_string().contains("in a terminal"));

    let config: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.path().join("qedseal.config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(config["trustedKeys"][0]["role"], "receipt");
    assert_eq!(config["adapterConfig"]["tsconfig"], "tsconfig.json");
    let agents = std::fs::read_to_string(repo.path().join("AGENTS.md")).unwrap();
    assert!(agents.contains("qedseal:begin"));

    let again = json(
        &qedseal(repo.path(), home.path())
            .args(["init", "--agents-md"])
            .output()
            .unwrap(),
    );
    assert_eq!(again["createdConfig"], false);
    assert_eq!(
        again["receiptKey"], r["receiptKey"],
        "the same key is reused"
    );
    assert_eq!(again["agentsMdUpdated"], false);
    let config2: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.path().join("qedseal.config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(config2["trustedKeys"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(repo.path().join("AGENTS.md"))
            .unwrap()
            .matches("qedseal:begin")
            .count(),
        1
    );
}

#[test]
fn init_trusts_an_existing_approval_key() {
    let repo = ts_repo();
    let home = tempfile::tempdir().unwrap();
    qedseal::crypto::keys::create_approval_key(&home.path().join("keys"), "a long passphrase")
        .unwrap();
    let r = json(
        &qedseal(repo.path(), home.path())
            .arg("init")
            .output()
            .unwrap(),
    );
    assert!(r["approvalKey"].as_str().unwrap().starts_with("ed25519:"));
    let config: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.path().join("qedseal.config.json")).unwrap(),
    )
    .unwrap();
    let roles: Vec<&str> = config["trustedKeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["receipt", "approval"]);
}

#[test]
fn another_adapter_plugs_in_without_changing_the_core() {
    let repo = ts_repo();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        repo.path().join("my-adapter.cjs"),
        r#"require("readline").createInterface({ input: process.stdin }).on("line", (l) => {
  const r = JSON.parse(l);
  const out = r.method === "detect" ? { supported: true, reasons: ["my adapter"], suggested: {} } : {};
  process.stdout.write(JSON.stringify({ id: r.id, result: out }) + "\n");
  if (r.method === "shutdown") process.exit(0);
});"#,
    )
    .unwrap();
    let out = qedseal(repo.path(), home.path())
        .args([
            "init",
            "--adapter-command",
            "node",
            "--adapter-command",
            "my-adapter.cjs",
            "--adapter-id",
            "mine",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = json(&out);
    assert_eq!(r["adapter"], "mine");
    assert_eq!(r["detected"][0], "my adapter");
}

#[test]
fn init_outside_git_is_a_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let out = qedseal(dir.path(), home.path())
        .arg("init")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(json(&out)["error"]["kind"], "not-a-git-repo");
}

#[test]
fn scope_and_spec_draft_and_list() {
    let repo = ts_repo();
    let home = tempfile::tempdir().unwrap();
    qedseal(repo.path(), home.path())
        .arg("init")
        .assert()
        .success();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "-q", "-m", "init qedseal"]);
    std::fs::write(
        repo.path().join("src/m.ts"),
        "export function add(a: number, b: number): number {\n  return b + a;\n}\n",
    )
    .unwrap();
    git(repo.path(), &["commit", "-q", "-am", "agent change"]);

    let scope = json(
        &qedseal(repo.path(), home.path())
            .args(["scope", "--base", "HEAD~1"])
            .output()
            .unwrap(),
    );
    assert_eq!(scope["functions"][0]["name"], "add");

    let list = json(
        &qedseal(repo.path(), home.path())
            .args(["spec", "list", "--base", "HEAD~1"])
            .output()
            .unwrap(),
    );
    assert_eq!(list[0]["label"], "S0");

    let d = json(
        &qedseal(repo.path(), home.path())
            .args(["spec", "draft", "--function", "add", "--base", "HEAD~1"])
            .output()
            .unwrap(),
    );
    assert_eq!(d["specFile"], "src/m.qed.ts");
    let list = json(
        &qedseal(repo.path(), home.path())
            .args(["spec", "list", "--base", "HEAD~1"])
            .output()
            .unwrap(),
    );
    assert_eq!(list[0]["label"], "S1", "a draft is never approved");
}

#[test]
fn spec_approve_refuses_without_a_terminal_and_under_mcp() {
    let repo = ts_repo();
    let home = tempfile::tempdir().unwrap();
    for mcp in [false, true] {
        let mut cmd = qedseal(repo.path(), home.path());
        if mcp {
            cmd.env("QEDSEAL_MCP", "1");
        }
        let out = cmd
            .args(["spec", "approve", "src/m.qed.ts"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(3));
        assert_eq!(json(&out)["error"]["kind"], "approval-requires-tty");
        let out = qedseal(repo.path(), home.path())
            .args(["spec", "approve", "--reviewed", "src/m.qed.ts"])
            .output()
            .unwrap();
        assert_eq!(
            json(&out)["error"]["kind"],
            "approval-requires-tty",
            "a review is human-only too"
        );
    }
}

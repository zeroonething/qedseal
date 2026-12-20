//! The MCP server over real stdio: handshake, tool list, the approval
//! boundary, and one tool call against a repository.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(dir: &Path) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_qedseal"))
            .arg("-C")
            .arg(dir)
            .arg("mcp")
            .env("QEDSEAL_HOME", dir.join(".home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut m = Mcp {
            child,
            stdin,
            stdout,
            next: 1,
        };
        let init = m.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "qedseal-test", "version": "0" } }),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "qedseal", "{init}");
        assert!(
            init["result"]["instructions"]
                .as_str()
                .unwrap()
                .contains("cannot approve")
        );
        m.notify("notifications/initialized");
        m
    }

    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str) {
        self.send(json!({ "jsonrpc": "2.0", "method": method }));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "server closed stdout"
            );
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == json!(id) {
                return v;
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> (bool, Value) {
        let r = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &r["result"];
        let text = result["content"][0]["text"].as_str().unwrap_or("null");
        (
            result["isError"].as_bool().unwrap_or(false),
            serde_json::from_str(text).unwrap_or(Value::Null),
        )
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn git_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(d)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.com",
                    "-c",
                    "commit.gpgsign=false"
                ])
                .args(args)
                .status()
                .unwrap()
                .success()
        )
    };
    std::fs::write(d.join("a.ts"), "export function one() { return 1; }\n").unwrap();
    std::fs::write(d.join(".gitignore"), ".home\n").unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "base"]);
    std::fs::write(d.join("a.ts"), "export function one() { return 2 - 1; }\n").unwrap();
    git(&["commit", "-q", "-am", "change"]);
    dir
}

#[test]
fn lists_the_loop_tools_and_no_approve_tool() {
    let repo = git_repo();
    let mut m = Mcp::start(repo.path());
    let list = m.request("tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for want in [
        "qedseal_init",
        "qedseal_scope",
        "qedseal_spec_list",
        "qedseal_spec_draft",
        "qedseal_run",
        "qedseal_explain",
        "qedseal_receipt",
        "qedseal_verify",
        "qedseal_fetch_receipt",
    ] {
        assert!(names.contains(&want), "missing {want} in {names:?}");
    }
    assert!(
        !names.iter().any(|n| n.contains("approve")),
        "no tool may approve a spec: {names:?}"
    );
}

#[test]
fn approving_through_mcp_is_refused() {
    let repo = git_repo();
    let mut m = Mcp::start(repo.path());
    let (is_error, body) = m.call("qedseal_spec_approve", json!({ "specFile": "a.qed.ts" }));
    assert!(is_error);
    assert_eq!(body["error"]["kind"], "approval-requires-tty");
}

#[test]
fn scope_works_through_mcp() {
    let repo = git_repo();
    let mut m = Mcp::start(repo.path());
    let (is_error, body) = m.call("qedseal_scope", json!({ "base": "HEAD~1" }));
    assert!(!is_error, "{body}");
    assert_eq!(body["functions"][0]["name"], "one");
    let (is_error, body) = m.call("qedseal_explain", json!({}));
    assert!(is_error);
    assert_eq!(body["error"]["kind"], "usage");
}

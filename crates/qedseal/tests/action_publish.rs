//! The action's publish step (scripts/action/publish.sh): two jobs publishing
//! to the same remote at once both land, through fetch, publish and retry.

use qedseal::core::types::*;
use qedseal::crypto::keys;
use qedseal::receipt::{build_statement, sign_local, write_receipt};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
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
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/action/publish.sh")
}

fn receipt_for(d: &Path, out: &Path, base: &str, head: &str) -> PathBuf {
    git(d, &["checkout", "-q", "--detach", head]);
    let result = RunResult {
        adapter: "typescript".into(),
        base: base.into(),
        head: head.into(),
        claims: vec![],
        weakenings: vec![],
        verdict: Verdict::Accepted,
        tools: vec![],
        settings: RunSettings::default(),
    };
    let st = build_statement(d, &result, "2026-12-20T10:00:00Z").unwrap();
    let r = sign_local(&st, &keys::generate().unwrap()).unwrap();
    let path = out.join(format!("{head}.json"));
    write_receipt(&path, &r).unwrap();
    git(d, &["checkout", "-q", "main"]);
    path
}

#[cfg(unix)]
#[test]
fn concurrent_publishes_both_land() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    let work = t.join("work");
    std::fs::create_dir(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    let mut commits = Vec::new();
    for i in 0..3 {
        std::fs::write(work.join("a.txt"), format!("{i}\n")).unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", &i.to_string()]);
        commits.push(git(&work, &["rev-parse", "HEAD"]));
    }
    let r1 = receipt_for(&work, t, &commits[0], &commits[1]);
    let r2 = receipt_for(&work, t, &commits[1], &commits[2]);
    let remote = t.join("remote.git");
    git(
        t,
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );

    let bin_dir = Path::new(env!("CARGO_BIN_EXE_qedseal"))
        .parent()
        .unwrap()
        .to_path_buf();
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut jobs = Vec::new();
    for (name, receipt) in [("a", &r1), ("b", &r2)] {
        let clone = t.join(name);
        git(
            t,
            &[
                "clone",
                "-q",
                remote.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        jobs.push(
            Command::new("bash")
                .arg(script())
                .arg(receipt)
                .current_dir(&clone)
                .env("PATH", &path)
                .env("QEDSEAL_PUBLISH_ATTEMPTS", "8")
                .output_async(),
        );
    }
    for job in jobs {
        let o = job.join().unwrap();
        assert!(
            o.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    }
    let index: serde_json::Value =
        serde_json::from_str(&git(&remote, &["show", "qedseal-receipts:index.json"])).unwrap();
    let mut listed: Vec<String> = index["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["commit"].as_str().unwrap().to_string())
        .collect();
    listed.sort();
    let mut want = vec![commits[1].clone(), commits[2].clone()];
    want.sort();
    assert_eq!(listed, want);
    let files = git(
        &remote,
        &["ls-tree", "-r", "--name-only", "qedseal-receipts"],
    );
    assert!(files.contains(&format!("receipts/{}.json", commits[1])));
    assert!(files.contains(&format!("receipts/{}.json", commits[2])));
}

trait OutputAsync {
    fn output_async(&mut self) -> std::thread::JoinHandle<std::process::Output>;
}

impl OutputAsync for Command {
    fn output_async(&mut self) -> std::thread::JoinHandle<std::process::Output> {
        let child = self
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::spawn(move || child.wait_with_output().unwrap())
    }
}

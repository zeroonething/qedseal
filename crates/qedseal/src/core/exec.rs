//! Running external tools with a hard timeout and a scrubbed environment.

use super::types::{RunCommand, Verdict};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ExecResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// Set when the process could not be started (e.g. command not found).
    pub spawn_error: Option<String>,
    pub duration_ms: u64,
}

const MAX_OUTPUT: usize = 1_000_000;

/// Environment variables forwarded to child tools. Everything else in the
/// parent environment (tokens, cloud credentials) is dropped.
pub const PASSTHROUGH_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SystemRoot",
    "ComSpec",
    "PATHEXT",
    "APPDATA",
    "LOCALAPPDATA",
    "npm_config_cache",
    // Where language toolchains and their caches live. These locate tools;
    // they carry no credentials.
    "JAVA_HOME",
    "GOPATH",
    "GOROOT",
    "GOCACHE",
    "GOMODCACHE",
    "GOFLAGS",
    "GOTOOLCHAIN",
    "CARGO_HOME",
    "CARGO_TARGET_DIR",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "DOTNET_ROOT",
    "DOTNET_CLI_HOME",
    "NUGET_PACKAGES",
    "GRADLE_USER_HOME",
    "M2_HOME",
    "KOTLIN_HOME",
    "PUB_CACHE",
    "FLUTTER_ROOT",
    "MIX_HOME",
    "HEX_HOME",
    "GEM_HOME",
    "GEM_PATH",
    "BUNDLE_PATH",
    "RBENV_ROOT",
    "RBENV_VERSION",
    "COMPOSER_HOME",
    "DEVELOPER_DIR",
    "SDKROOT",
    "CC",
    "CXX",
    "CPATH",
    "LIBRARY_PATH",
    "PKG_CONFIG_PATH",
];

pub fn child_env(extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = PASSTHROUGH_ENV
        .iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| ((*k).to_string(), v)))
        .collect();
    env.push(("CI".into(), "1".into()));
    env.push(("FORCE_COLOR".into(), "0".into()));
    env.push(("NO_COLOR".into(), "1".into()));
    env.extend(extra.iter().cloned());
    env
}

fn read_capped(mut r: impl Read) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < MAX_OUTPUT {
                    buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[cfg(unix)]
fn kill_tree(pid: u32) {
    // The child leads its own process group; kill the whole group.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

#[cfg(not(unix))]
fn kill_tree(_pid: u32) {}

/// Run `argv` in `cwd`, killing it (and its process group) after `timeout`.
pub fn run_process(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
    extra_env: &[(String, String)],
    input: Option<&str>,
) -> ExecResult {
    let started = Instant::now();
    let Some((program, args)) = argv.split_first() else {
        return ExecResult {
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
            spawn_error: Some("empty command".into()),
            duration_ms: 0,
        };
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(child_env(extra_env))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return ExecResult {
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                timed_out: false,
                spawn_error: Some(format!("{program}: {e}")),
                duration_ms: started.elapsed().as_millis() as u64,
            };
        }
    };
    // Dropping stdin closes it, so tools that read input see EOF.
    if let (Some(mut stdin), Some(text)) = (child.stdin.take(), input) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child
        .stdout
        .take()
        .map(|s| std::thread::spawn(move || read_capped(s)));
    let err = child
        .stderr
        .take()
        .map(|s| std::thread::spawn(move || read_capped(s)));
    let pid = child.id();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    kill_tree(pid);
                    let _ = child.kill();
                    break child.wait().ok();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };
    // A grandchild may still hold the pipes open; make sure the group is gone.
    if timed_out {
        kill_tree(pid);
    }
    let stdout = out.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = err.and_then(|h| h.join().ok()).unwrap_or_default();
    ExecResult {
        exit_code: status.and_then(|s| s.code()),
        stdout,
        stderr,
        timed_out,
        spawn_error: None,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}

pub fn run_command(root: &Path, cmd: &RunCommand) -> ExecResult {
    run_process(
        &cmd.argv,
        &root.join(&cmd.cwd),
        Duration::from_millis(cmd.timeout_ms),
        &[],
        None,
    )
}

/// Exit 0 is accepted, a normal non-zero exit is refused, and anything that
/// kept the tool from finishing (timeout, spawn failure, killed by a signal)
/// is could-not-tell. A limit is never reported as a refusal.
pub fn tool_verdict(r: &ExecResult) -> Verdict {
    if r.timed_out || r.spawn_error.is_some() {
        return Verdict::CouldNotTell;
    }
    match r.exit_code {
        Some(0) => Verdict::Accepted,
        Some(_) => Verdict::Refused,
        None => Verdict::CouldNotTell,
    }
}

/// The last `n` lines of some output, for summaries.
pub fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

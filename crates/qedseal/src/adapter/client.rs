//! The core's side of the adapter protocol (docs/adapter-protocol.md): spawn
//! the adapter process, send one newline-delimited JSON request at a time, and
//! read its response. A request that times out, or an adapter that dies, is an
//! `adapter-failed` error; the ladder turns that into could-not-tell.

use crate::core::config::QedConfig;
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::exec::child_env;
use crate::core::types::{FunctionRef, RunSettings, SpecRef, StepResult, ToolVersion};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

/// Extra time on top of a step's own timeout before the core gives up on the adapter.
pub const PROTOCOL_MARGIN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Deserialize)]
pub struct DetectResult {
    pub supported: bool,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default)]
    pub suggested: Value,
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    kind: String,
    message: String,
    #[serde(default)]
    next: Option<String>,
}

pub struct AdapterClient {
    root: PathBuf,
    adapter_config: Value,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
    pub id: String,
}

fn failed(msg: impl Into<String>) -> QedError {
    QedError::new(ErrorKind::AdapterFailed, msg)
}

impl AdapterClient {
    /// Start the adapter named in `config.adapter.command`, from `root`.
    pub fn spawn(root: &Path, config: &QedConfig) -> QedResult<Self> {
        let argv = &config.adapter.command;
        let Some((program, args)) = argv.split_first() else {
            return Err(QedError::new(
                ErrorKind::Usage,
                "adapter.command in qedseal.config.json is empty",
            )
            .at("qedseal.config.json", None));
        };
        // A built-in adapter runs from this very binary, whatever is on PATH.
        let program: std::ffi::OsString =
            if program == "qedseal" && args.first().is_some_and(|a| a == "adapter") {
                std::env::current_exe()
                    .map(|p| p.into_os_string())
                    .unwrap_or_else(|_| program.into())
            } else {
                program.into()
            };
        let mut cmd = Command::new(&program);
        cmd.args(args)
            .current_dir(root)
            .env_clear()
            .envs(child_env(&[]))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let install = match config.adapter.id.as_str() {
            "python" => {
                "pip install 'qedseal-python[all]' into the project's environment (uv add --dev 'qedseal-python[all]' with uv)"
            }
            "typescript" => "npm install --save-dev @qedseal/typescript",
            _ => {
                "the adapter is built into qedseal; install the language's toolchain (qedseal doctor says what is missing)"
            }
        };
        let mut child = cmd.spawn().map_err(|e| {
            failed(format!("could not start adapter `{}`: {e}", argv.join(" "))).next(format!(
                "{install} (or fix adapter.command in qedseal.config.json)"
            ))
        })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| failed("adapter has no stdout"))?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(AdapterClient {
            root: root.to_path_buf(),
            adapter_config: config.adapter_config.clone(),
            stdin: child.stdin.take(),
            child,
            lines: rx,
            next_id: 1,
            id: config.adapter.id.clone(),
        })
    }

    /// Send one request and wait up to `timeout` for its response.
    pub fn request<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> QedResult<T> {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({ "id": id, "method": method, "params": params }).to_string() + "\n";
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| failed("adapter stdin is closed"))?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.flush())
            .map_err(|e| failed(format!("adapter stopped reading requests: {e}")))?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(failed(format!(
                        "adapter did not answer `{method}` within {}s",
                        timeout.as_secs()
                    )));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(failed(format!("adapter exited while handling `{method}`")));
                }
            };
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                return Err(failed(format!(
                    "adapter wrote a non-JSON line to stdout: {}",
                    line.chars().take(200).collect::<String>()
                )));
            };
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue; // a stale response to an earlier, timed-out request
            }
            if let Some(err) = msg.get("error") {
                let body: ErrorBody = serde_json::from_value(err.clone()).map_err(|_| {
                    failed(format!("adapter returned a malformed error for `{method}`"))
                })?;
                let mut e = failed(format!(
                    "adapter `{method}` failed ({}): {}",
                    body.kind, body.message
                ));
                if let Some(n) = body.next {
                    e = e.next(n);
                }
                return Err(e);
            }
            let result = msg.get("result").cloned().unwrap_or(Value::Null);
            return serde_json::from_value(result).map_err(|e| {
                failed(format!(
                    "adapter returned an unexpected `{method}` result: {e}"
                ))
            });
        }
    }

    pub fn detect(&mut self) -> QedResult<DetectResult> {
        let root = self.root.display().to_string();
        self.request("detect", json!({ "root": root }), PROTOCOL_MARGIN)
    }

    pub fn tool_versions(&mut self) -> QedResult<Vec<ToolVersion>> {
        let p = json!({ "root": self.root.display().to_string(), "adapterConfig": self.adapter_config });
        self.request("toolVersions", p, PROTOCOL_MARGIN)
    }

    fn step_params(
        &self,
        settings: &RunSettings,
        changed_files: &[String],
        functions: &[FunctionRef],
    ) -> Value {
        json!({
            "root": self.root.display().to_string(),
            "adapterConfig": self.adapter_config,
            "settings": settings,
            "changedFiles": changed_files,
            "functions": functions,
        })
    }

    fn step_timeout(settings: &RunSettings) -> Duration {
        Duration::from_millis(settings.step_timeout_ms) + PROTOCOL_MARGIN
    }

    pub fn t0(
        &mut self,
        settings: &RunSettings,
        changed_files: &[String],
        functions: &[FunctionRef],
    ) -> QedResult<Vec<StepResult>> {
        let p = self.step_params(settings, changed_files, functions);
        // tsc and eslint each get the step timeout.
        self.request("t0", p, Self::step_timeout(settings) * 2)
    }

    pub fn t1(
        &mut self,
        settings: &RunSettings,
        changed_files: &[String],
        functions: &[FunctionRef],
    ) -> QedResult<Vec<StepResult>> {
        let p = self.step_params(settings, changed_files, functions);
        self.request("t1", p, Self::step_timeout(settings))
    }

    pub fn t2(
        &mut self,
        settings: &RunSettings,
        function: &FunctionRef,
        spec: &SpecRef,
    ) -> QedResult<Vec<StepResult>> {
        let p = json!({
            "root": self.root.display().to_string(),
            "adapterConfig": self.adapter_config,
            "settings": settings,
            "function": function,
            "spec": spec,
        });
        // properties and mutation each get the step timeout.
        self.request("t2", p, Self::step_timeout(settings) * 2)
    }

    /// The T4 check for one function. `Ok(None)` when the adapter has no T4
    /// check: per the protocol it answers a `usage` error whose message starts
    /// with "unknown method".
    pub fn t4(
        &mut self,
        settings: &RunSettings,
        function: &FunctionRef,
        spec: &SpecRef,
    ) -> QedResult<Option<Vec<StepResult>>> {
        let p = json!({
            "root": self.root.display().to_string(),
            "adapterConfig": self.adapter_config,
            "settings": settings,
            "function": function,
            "spec": spec,
        });
        match self.request("t4", p, Self::step_timeout(settings)) {
            Ok(steps) => Ok(Some(steps)),
            Err(e) if e.message.contains("failed (usage): unknown method") => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The T3 differential test of one function against its translated Dafny
    /// model. `Ok(None)` when the adapter has no such check.
    pub fn differential(
        &mut self,
        settings: &RunSettings,
        function: &FunctionRef,
        spec: &SpecRef,
        model: &crate::ladder::dafny::Translated,
    ) -> QedResult<Option<Vec<StepResult>>> {
        let p = json!({
            "root": self.root.display().to_string(),
            "adapterConfig": self.adapter_config,
            "settings": settings,
            "function": function,
            "spec": spec,
            "model": {
                "file": model.file,
                "name": model.name,
                "path": model.path.display().to_string(),
            },
        });
        match self.request("differential", p, Self::step_timeout(settings)) {
            Ok(steps) => Ok(Some(steps)),
            Err(e) if e.message.contains("failed (usage): unknown method") => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Ask the adapter to exit, then make sure it has.
    pub fn shutdown(mut self) {
        let _: QedResult<Value> = self.request("shutdown", json!({}), Duration::from_secs(5));
        self.stdin.take();
        let _ = self.child.wait();
    }
}

impl Drop for AdapterClient {
    fn drop(&mut self) {
        self.stdin.take();
        if let Ok(None) = self.child.try_wait() {
            #[cfg(unix)]
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGKILL);
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

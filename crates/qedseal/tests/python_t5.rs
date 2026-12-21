//! T5 end to end on the Python fixture (`fixtures/example-python`): the Dafny
//! model of `clamp` (`src/shop/pricing.qed.dfy`) proven and differential-tested
//! against the shipped function, through the real binary, the real Python
//! adapter and a real Dafny.
//!
//! These tests need `adapters/python/.venv` (see python_e2e.rs) and `dafny`
//! (4.11) on PATH. Without the venv they say so and pass; without Dafny they
//! pass too, unless QEDSEAL_REQUIRE_DAFNY=1 (set in CI), where they fail.

use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn venv_bin() -> Option<PathBuf> {
    let bin = repo_root().join("adapters/python/.venv/bin");
    bin.join("python3").exists().then_some(bin)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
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

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == "__pycache__" || name == ".mypy_cache" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(&name));
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

struct Repo {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: tempfile::TempDir,
    bin: PathBuf,
    base: String,
}

impl Repo {
    fn qedseal(&self) -> Command {
        let path = format!(
            "{}:{}",
            self.bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut c = Command::cargo_bin("qedseal").unwrap();
        c.env("QEDSEAL_HOME", self.home.path())
            .env("PATH", path)
            .env_remove("QEDSEAL_MCP")
            .env_remove("VIRTUAL_ENV")
            .arg("--json")
            .arg("-C")
            .arg(&self.root);
        c
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let out = self.qedseal().args(args).output().unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{e}: {}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (out.status.code().unwrap_or(-1), v)
    }

    fn run(&self) -> (i32, Value) {
        let base = self.base.clone();
        self.json(&["run", "--base", &base])
    }

    /// Replace `from` (which must occur exactly once) in `file`.
    fn edit(&self, file: &str, from: &str, to: &str) {
        let p = self.root.join(file);
        let text = std::fs::read_to_string(&p).unwrap();
        assert_eq!(text.matches(from).count(), 1, "{file}: {from:?}");
        std::fs::write(p, text.replace(from, to)).unwrap();
    }

    fn commit(&self, msg: &str) {
        git(&self.root, &["add", "-A"]);
        git(&self.root, &["commit", "-q", "-m", msg]);
    }
}

const SPEC: &str = "src/shop/pricing.qed.py";
const MODEL: &str = "src/shop/pricing.qed.dfy";

fn dafny_available() -> bool {
    let found = std::process::Command::new("dafny")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        assert!(
            std::env::var("QEDSEAL_REQUIRE_DAFNY").is_err(),
            "QEDSEAL_REQUIRE_DAFNY is set but dafny is not on PATH"
        );
        eprintln!("skipping: dafny is not on PATH");
    }
    found
}

/// The fixture in a git repository with QEDseal set up the way a developer
/// would: `qedseal init`, the spec and the clamp model approved with the human
/// key, all committed as the base.
fn setup() -> Option<Repo> {
    let Some(bin) = venv_bin() else {
        eprintln!(
            "skipped: adapters/python/.venv is missing (see crates/qedseal/tests/python_e2e.rs)"
        );
        return None;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    copy_dir(&repo_root().join("fixtures/example-python"), &root);
    std::fs::write(
        root.join(".gitignore"),
        "__pycache__/\n.mypy_cache/\n.hypothesis/\n",
    )
    .unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    let root = root.canonicalize().unwrap();
    let repo = Repo {
        _dir: dir,
        root,
        home: tempfile::tempdir().unwrap(),
        bin,
        base: String::new(),
    };
    repo.commit("fixture");
    let human = qedseal::crypto::keys::create_approval_key(
        &repo.home.path().join("keys"),
        "fixture passphrase",
    )
    .unwrap();
    let (code, init) = repo.json(&["init", "--no-approval-key"]);
    assert_eq!(code, 0, "{init:#}");
    assert_eq!(init["adapter"], "python", "{init:#}");
    // Dependencies are on PATH already; a clean checkout needs no install.
    let cfg_path = repo.root.join("qedseal.config.json");
    let mut cfg: Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
    cfg["verify"]["installCommand"] = Value::Array(Vec::new());
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    qedseal::spec::approve::approve_signed(&repo.root, SPEC, &human).unwrap();
    qedseal::spec::approve::approve_signed(&repo.root, MODEL, &human).unwrap();
    repo.commit("set up qedseal; approve the clamp model");
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    Some(Repo { base, ..repo })
}

fn claim<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["claims"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["function"]["name"] == name)
        .unwrap_or_else(|| panic!("no claim for {name}: {v:#}"))
}

fn step<'a>(c: &'a Value, name: &str) -> &'a Value {
    c["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == name)
        .unwrap_or_else(|| panic!("no step {name}: {c:#}"))
}

#[test]
fn an_approved_model_lifts_clamp_to_t5() {
    if venv_bin().is_some() && !dafny_available() {
        return;
    }
    let Some(repo) = setup() else {
        return;
    };
    // A correct refactor of clamp.
    repo.edit(
        "src/shop/pricing.py",
        "    return max(lo, min(x, hi))",
        "    if x < lo:\n        return lo\n    return min(x, hi)",
    );
    repo.commit("refactor clamp");
    let (code, v) = repo.run();
    let c = claim(&v, "clamp");
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["verdict"], "accepted", "{v:#}");
    assert_eq!(c["tier"], "T5", "{c:#}");
    assert_eq!(c["specLabel"], "S3", "{c:#}");
    assert_eq!(c["spec"]["t5"], true, "{c:#}");
    for (name, tier) in [("crosshair", "T4"), ("differential", "T3"), ("dafny", "T5")] {
        let s = step(c, name);
        assert_eq!(s["tier"], tier, "{name}: {s:#}");
        assert_eq!(s["verdict"], "accepted", "{name}: {s:#}");
    }
    let diff = step(c, "differential");
    assert_eq!(diff["details"]["model"], MODEL, "{diff:#}");
    assert!(
        diff["summary"]
            .as_str()
            .unwrap()
            .starts_with("clamp matched the proven model on 200 generated inputs"),
        "{diff:#}"
    );
    assert_eq!(step(c, "dafny")["details"]["model"], MODEL, "{c:#}");
}

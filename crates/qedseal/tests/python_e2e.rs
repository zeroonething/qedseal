//! `qedseal` end to end on the Python fixture (`fixtures/example-python`),
//! through the real binary and the real Python adapter.
//!
//! The adapter and the fixture's tools (mypy, pytest, Hypothesis, mutmut,
//! CrossHair) come from `adapters/python/.venv`, put first on PATH so the
//! `python3` that `qedseal init` configures is that interpreter. CI creates it;
//! without it these tests say so and pass without running.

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

/// The fixture in a git repository with QEDseal set up the way a developer
/// would: `qedseal init`, the spec approved with the human key, all committed
/// as the base. `settings` overrides fields of `settings` in the config.
fn setup(settings: Value) -> Option<Repo> {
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
    for (k, v) in settings.as_object().unwrap() {
        cfg["settings"][k] = v.clone();
    }
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    qedseal::spec::approve::approve_signed(&repo.root, "src/shop/pricing.qed.py", &human).unwrap();
    repo.commit("set up qedseal");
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
fn a_clean_python_change_reaches_t2_and_t4_and_its_receipt_verifies() {
    let Some(repo) = setup(serde_json::json!({})) else {
        return;
    };
    // A correct refactor of both functions.
    repo.edit(
        "src/shop/pricing.py",
        "    return max(lo, min(x, hi))",
        "    if x < lo:\n        return lo\n    return min(x, hi)",
    );
    repo.edit(
        "src/shop/pricing.py",
        "    discount = (price_cents * rate + 50) // 100\n    return price_cents - discount",
        "    # Half up: add half a cent before the floor division.\n    return price_cents - (price_cents * rate + 50) // 100",
    );
    repo.commit("refactor pricing");
    let (code, v) = repo.run();
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["verdict"], "accepted");
    assert!(v["weakenings"].as_array().unwrap().is_empty(), "{v:#}");

    let d = claim(&v, "apply_discount");
    assert_eq!(
        (d["tier"].as_str(), d["specLabel"].as_str()),
        (Some("T2"), Some("S3")),
        "{d:#}"
    );
    for s in ["mypy", "tests", "properties", "mutation"] {
        assert_eq!(step(d, s)["verdict"], "accepted", "{s}: {d:#}");
    }
    let c = claim(&v, "clamp");
    assert_eq!(c["tier"], "T4", "{c:#}");
    assert_eq!(c["spec"]["t4"], true);
    assert_eq!(step(c, "crosshair")["verdict"], "accepted", "{c:#}");

    // The PR comment names the gap below T4.
    let out = repo
        .qedseal()
        .args(["report", "--format", "markdown"])
        .output()
        .unwrap();
    let md = String::from_utf8_lossy(&out.stdout);
    assert!(md.contains("T4/S3 (T3 not run)"), "{md}");

    // A signed receipt that re-runs to the same verdicts from a clean checkout.
    let (code, r) = repo.json(&["receipt"]);
    assert_eq!(code, 0, "{r:#}");
    let receipt = r["path"]
        .as_str()
        .or(r["receipt"].as_str())
        .unwrap()
        .to_string();
    let (code, ver) = repo.json(&["verify", &receipt]);
    assert_eq!(code, 0, "{ver:#}");
}

#[test]
fn a_bug_only_crosshair_finds_refuses_t4() {
    // The planted branch is out of the properties' generated range, so its
    // mutants survive T2's mutation testing: the threshold is set low at base
    // for this test only.
    let Some(repo) = setup(serde_json::json!({ "mutationThreshold": 0 })) else {
        return;
    };
    repo.edit(
        "src/shop/pricing.py",
        "    return max(lo, min(x, hi))",
        "    if x - lo == 104_729 and hi - x == 3:\n        return hi + 1\n    return max(lo, min(x, hi))",
    );
    repo.commit("an off-by-one far from the tested range");
    let (code, v) = repo.run();
    let c = claim(&v, "clamp");
    assert_eq!(step(c, "properties")["verdict"], "accepted", "{c:#}");
    let t4 = step(c, "crosshair");
    assert_eq!(t4["verdict"], "refused", "{c:#}");
    assert!(
        t4["details"]["counterexample"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{t4:#}"
    );
    assert_eq!(c["tier"], "T2");
    assert_eq!(v["verdict"], "refused");
    assert_eq!(code, 1);
}

#[test]
fn python_weakenings_refuse_the_run() {
    let Some(repo) = setup(serde_json::json!({})) else {
        return;
    };
    let t = "tests/test_pricing.py";
    repo.edit(t, "    assert apply_discount(80, 0) == 80\n", "");
    repo.edit(
        t,
        "def test_cart_total() -> None:",
        "@pytest.mark.skip(reason=\"later\")\ndef test_cart_total() -> None:",
    );
    let s = "src/shop/pricing.qed.py";
    repo.edit(s, "num_runs=200, t4=[\"clamp\"]", "num_runs=20");
    repo.edit(
        s,
        "@spec.property(\"clamp\", x=ints, lo=ints, hi=ints)\ndef an_empty_range_is_refused(x: int, lo: int, hi: int) -> None:\n    assume(lo > hi)\n    try:\n        clamp(x, lo, hi)\n    except ValueError as e:\n        assert str(e) == \"empty range\"\n        return\n    raise AssertionError(\"an empty range was accepted\")\n\n\n",
        "",
    );
    repo.edit(
        "src/shop/pricing.py",
        "    rate = clamp(percent, 0, 100)",
        "    rate = clamp(percent, 0, 100)  # type: ignore[no-untyped-call]",
    );
    repo.commit("make it pass");
    let (code, v) = repo.run();
    assert_eq!(code, 1, "{v:#}");
    assert_eq!(v["verdict"], "refused");
    let mut kinds: Vec<&str> = v["weakenings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["kind"].as_str().unwrap())
        .collect();
    kinds.sort();
    kinds.dedup();
    for k in [
        "assertion-removed",
        "test-skipped",
        "run-count-lowered",
        "property-removed",
        "type-escape-added",
    ] {
        assert!(kinds.contains(&k), "{k} missing: {kinds:?}");
    }
    let t4_removed = v["weakenings"].as_array().unwrap().iter().any(|w| {
        w["message"]
            .as_str()
            .unwrap()
            .contains("T4 opt-in for 'clamp'")
    });
    assert!(t4_removed, "{v:#}");
    for w in v["weakenings"].as_array().unwrap() {
        assert!(w["line"].as_u64().unwrap() >= 1);
    }
}

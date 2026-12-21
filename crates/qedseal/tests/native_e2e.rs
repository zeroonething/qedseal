//! End to end for every built-in language adapter, on its fixture
//! (`fixtures/example-<language>`): `qedseal init` picks the adapter, a
//! correct refactor of `clamp` climbs the ladder with properties and mutation
//! testing accepted (and T4/T5 where the language has them), the signed
//! receipt verifies, and a planted off-by-one is refused.
//!
//! Each test needs its language's toolchain. Without it the test says so and
//! passes, unless QEDSEAL_REQUIRE_NATIVE names the language (or is `all`), as
//! in CI, where it fails. T5 steps also need `dafny` on PATH.

use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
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

const SKIP_DIRS: &[&str] = &[
    "target",
    "build",
    ".gradle",
    "bin",
    "obj",
    "_build",
    ".build",
    ".dart_tool",
    "vendor",
    "deps",
    ".bsp",
    "project/target",
    ".qedseal",
];

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if e.file_type().unwrap().is_dir() {
            if SKIP_DIRS.contains(&name.to_string_lossy().as_ref()) {
                continue;
            }
            copy_dir(&e.path(), &to.join(&name));
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

/// One language's fixture and the edits the tests make to it.
#[derive(Clone, Copy)]
struct Case {
    id: &'static str,
    /// A program whose presence means the toolchain is installed.
    tool: &'static str,
    source: &'static str,
    spec: &'static str,
    /// The Dafny model, for languages with T5.
    model: Option<&'static str>,
    function: &'static str,
    /// A correct rewrite of clamp: (from, to).
    refactor: (&'static str, &'static str),
    /// A planted off-by-one: (from, to), applied to the base.
    bug: (&'static str, &'static str),
    /// T4 opt-in present in the fixture's spec.
    t4: bool,
    /// Extra gitignore lines (build output).
    ignore: &'static str,
    /// Commands that fetch dependencies into the fixture (run before the
    /// first commit; `qedseal verify` runs the configured install command).
    install: &'static [&'static [&'static str]],
}

fn required(id: &str) -> bool {
    std::env::var("QEDSEAL_REQUIRE_NATIVE")
        .is_ok_and(|v| v == "all" || v.split(',').any(|x| x.trim() == id))
}

fn have(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
}

fn dafny() -> bool {
    let found = have("dafny");
    assert!(
        found || std::env::var("QEDSEAL_REQUIRE_DAFNY").map_or(true, |v| v.is_empty()),
        "QEDSEAL_REQUIRE_DAFNY is set but dafny is not on PATH"
    );
    found
}

struct Repo {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: tempfile::TempDir,
    base: String,
}

impl Repo {
    fn qedseal(&self) -> Command {
        let mut c = Command::cargo_bin("qedseal").unwrap();
        c.env("QEDSEAL_HOME", self.home.path())
            .env_remove("QEDSEAL_MCP")
            .arg("--json")
            .arg("-C")
            .arg(&self.root);
        c
    }

    fn json_env(&self, args: &[&str], env: &[(&str, &str)]) -> (i32, Value) {
        let mut cmd = self.qedseal();
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.args(args).output().unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{e}: {}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (out.status.code().unwrap_or(-1), v)
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        self.json_env(args, &[])
    }

    fn run(&self) -> (i32, Value) {
        let base = self.base.clone();
        self.json(&["run", "--base", &base])
    }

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

fn setup(c: &Case) -> Option<Repo> {
    setup_with(c, |_| {})
}

/// [`setup`], with changes to the fixture before its first commit.
fn setup_with(c: &Case, change: impl FnOnce(&Path)) -> Option<Repo> {
    if std::env::var("QEDSEAL_SKIP_NATIVE").is_ok() && !required(c.id) {
        eprintln!("skipping {}: QEDSEAL_SKIP_NATIVE is set", c.id);
        return None;
    }
    if !have(c.tool) {
        assert!(
            !required(c.id),
            "QEDSEAL_REQUIRE_NATIVE names {} but `{}` is not on PATH",
            c.id,
            c.tool
        );
        eprintln!("skipping {}: `{}` is not on PATH", c.id, c.tool);
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    copy_dir(
        &repo_root().join(format!("fixtures/example-{}", c.id)),
        &root,
    );
    std::fs::write(
        root.join(".gitignore"),
        format!(".qedseal/cache/\n{}\n", c.ignore),
    )
    .unwrap();
    change(&root);
    git(&root, &["init", "-q", "-b", "main"]);
    for argv in c.install {
        let out = std::process::Command::new(argv[0])
            .args(&argv[1..])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{argv:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let root = root.canonicalize().unwrap();
    let repo = Repo {
        _dir: dir,
        root,
        home: tempfile::tempdir().unwrap(),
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
    assert_eq!(init["adapter"], c.id, "{init:#}");
    let cfg_path = repo.root.join("qedseal.config.json");
    let mut cfg: Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
    // The toolchain's caches are warm; a clean checkout needs no install
    // unless dependencies live in the project (vendor/, deps/).
    if c.install.is_empty() {
        cfg["verify"]["installCommand"] = Value::Array(Vec::new());
    }
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    qedseal::spec::approve::approve_signed(&repo.root, c.spec, &human).unwrap();
    if let Some(m) = c.model {
        qedseal::spec::approve::approve_signed(&repo.root, m, &human).unwrap();
    }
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

fn e2e(c: &Case) {
    let Some(repo) = setup(c) else { return };
    // A correct refactor climbs the ladder.
    repo.edit(c.source, c.refactor.0, c.refactor.1);
    repo.commit("refactor clamp");
    let (code, v) = repo.run();
    let cl = claim(&v, c.function);
    for s in ["properties", "mutation"] {
        assert_eq!(step(cl, s)["verdict"], "accepted", "{}: {s}: {cl:#}", c.id);
    }
    assert_eq!(cl["specLabel"], "S3", "{cl:#}");
    let t5 = c.model.is_some() && dafny();
    if c.t4 {
        let t4 = cl["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tier"] == "T4")
            .unwrap_or_else(|| panic!("no T4 step: {cl:#}"));
        assert_eq!(t4["verdict"], "accepted", "{}: {cl:#}", c.id);
    }
    if t5 {
        assert_eq!(
            step(cl, "differential")["verdict"],
            "accepted",
            "{}: {cl:#}",
            c.id
        );
        assert_eq!(step(cl, "dafny")["verdict"], "accepted", "{}: {cl:#}", c.id);
        assert_eq!(cl["tier"], "T5", "{cl:#}");
    } else if c.t4 {
        assert_eq!(cl["tier"], "T4", "{cl:#}");
    } else {
        assert_eq!(cl["tier"], "T2", "{cl:#}");
    }
    if c.model.is_none() || t5 {
        assert_eq!(code, 0, "{v:#}");
        assert_eq!(v["verdict"], "accepted", "{v:#}");
        // A signed receipt that re-runs to the same verdicts.
        let (code, r) = repo.json(&["receipt"]);
        assert_eq!(
            code,
            0,
            "{r:#}\n{}",
            git(&repo.root, &["status", "--short"])
        );
        let receipt = r["path"]
            .as_str()
            .or(r["receipt"].as_str())
            .unwrap()
            .to_string();
        let (code, ver) = repo.json(&["verify", &receipt]);
        assert_eq!(code, 0, "{}: {ver:#}", c.id);
    }

    // A planted off-by-one on the base is refused.
    git(&repo.root, &["checkout", "-q", "-b", "bug", &repo.base]);
    repo.edit(c.source, c.bug.0, c.bug.1);
    repo.commit("off by one");
    let (code, v) = repo.run();
    assert_eq!(v["verdict"], "refused", "{}: {v:#}", c.id);
    assert_eq!(code, 1, "{v:#}");
}

const GO: Case = Case {
    id: "go",
    tool: "go",
    source: "pricing/clamp.go",
    spec: "pricing/clamp_qed_test.go",
    model: Some("pricing/clamp.qed.dfy"),
    function: "Clamp",
    refactor: (
        "\tif x > hi {\n\t\treturn hi\n\t}\n\treturn x",
        "\treturn min(x, hi)",
    ),
    bug: (
        "\tif x > hi {\n\t\treturn hi\n\t}",
        "\tif x > hi {\n\t\treturn hi - 1\n\t}",
    ),
    t4: false,
    ignore: "",
    install: &[],
};

#[test]
fn go_fixture() {
    e2e(&GO);
}

const RUST: Case = Case {
    id: "rust",
    tool: "cargo",
    source: "src/pricing.rs",
    spec: "src/pricing.qed.rs",
    model: Some("src/pricing.qed.dfy"),
    function: "clamp",
    refactor: (
        "    if x > hi {\n        return hi;\n    }\n    x",
        "    x.min(hi)",
    ),
    bug: (
        "    if x > hi {\n        return hi;\n    }",
        "    if x > hi {\n        return hi - 1;\n    }",
    ),
    t4: true,
    ignore: "target/",
    install: &[],
};

#[test]
fn rust_fixture() {
    e2e(&RUST);
}

#[test]
fn a_missing_toolchain_is_could_not_tell() {
    let Some(repo) = setup(&GO) else { return };
    repo.edit(GO.source, GO.refactor.0, GO.refactor.1);
    repo.commit("refactor clamp");
    let base = repo.base.clone();
    // Only git is reachable. (Some systems keep `go` in /usr/bin beside it.)
    let bin = tempfile::tempdir().unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|d| d.join("git"))
        .find(|p| p.is_file())
        .unwrap();
    std::os::unix::fs::symlink(git, bin.path().join("git")).unwrap();
    let path = bin.path().display().to_string();
    let (code, v) = repo.json_env(&["run", "--base", &base], &[("PATH", &path)]);
    assert_eq!(v["verdict"], "could-not-tell", "{v:#}");
    assert_eq!(code, 3, "{v:#}");
    let cl = claim(&v, "Clamp");
    let build = step(cl, "build");
    assert_eq!(build["verdict"], "could-not-tell", "{build:#}");
    assert!(
        build["summary"].as_str().unwrap().contains("go.dev"),
        "{build:#}"
    );
}

const JAVA: Case = Case {
    id: "java",
    tool: "mvn",
    source: "src/main/java/shop/Pricing.java",
    spec: "src/test/java/shop/PricingQedTest.java",
    model: Some("src/main/java/shop/Pricing.qed.dfy"),
    function: "Pricing.clamp",
    refactor: (
        "        if (x > hi) {\n            return hi;\n        }\n        return x;",
        "        return Math.min(x, hi);",
    ),
    bug: ("            return hi;", "            return hi - 1;"),
    t4: false,
    ignore: "target/",
    install: &[],
};

#[test]
fn java_fixture() {
    e2e(&JAVA);
}

const KOTLIN: Case = Case {
    id: "kotlin",
    tool: "gradle",
    source: "src/main/kotlin/shop/Pricing.kt",
    spec: "src/test/kotlin/shop/PricingQedTest.kt",
    model: Some("src/main/kotlin/shop/Pricing.qed.dfy"),
    function: "clamp",
    refactor: (
        "    if (x > hi) {\n        return hi\n    }\n    return x",
        "    return minOf(x, hi)",
    ),
    bug: ("        return hi\n", "        return hi - 1\n"),
    t4: false,
    ignore: "build/\n.gradle/\n.kotlin/",
    install: &[],
};

#[test]
fn kotlin_fixture() {
    e2e(&KOTLIN);
}

const CSHARP: Case = Case {
    id: "csharp",
    tool: "dotnet",
    source: "src/Shop/Pricing.cs",
    spec: "src/Shop/Pricing.qed.cs",
    model: Some("src/Shop/Pricing.qed.dfy"),
    function: "Pricing.Clamp",
    refactor: (
        "        if (x > hi)\n        {\n            return hi;\n        }\n        return x;",
        "        return Math.Min(x, hi);",
    ),
    bug: ("            return hi;", "            return hi - 1;"),
    t4: false,
    ignore: "bin/\nobj/",
    install: &[],
};

#[test]
fn csharp_fixture() {
    e2e(&CSHARP);
}

const PHP: Case = Case {
    id: "php",
    tool: "composer",
    source: "src/Pricing.php",
    spec: "tests/qed/src/Pricing.qed.php",
    model: None,
    function: "Pricing.clamp",
    refactor: (
        "        if ($x > $hi) {\n            return $hi;\n        }\n        return $x;",
        "        return min($x, $hi);",
    ),
    bug: ("            return $hi;", "            return $hi - 1;"),
    t4: false,
    ignore: "vendor/\n.phpunit.result.cache\n.phpunit.cache/",
    install: &[&["composer", "install", "--quiet", "--no-interaction"]],
};

#[test]
fn php_fixture() {
    e2e(&PHP);
}

const RUBY: Case = Case {
    id: "ruby",
    tool: "bundle",
    source: "lib/shop/pricing.rb",
    spec: "test/qed/lib/shop/pricing.qed.rb",
    model: None,
    function: "Shop.Pricing.clamp",
    refactor: (
        "      if x > hi\n        return hi\n      end\n      x",
        "      [x, hi].min",
    ),
    bug: ("        return hi\n", "        return hi - 1\n"),
    t4: false,
    ignore: "",
    install: &[&["bundle", "install", "--quiet"]],
};

#[test]
fn ruby_fixture() {
    e2e(&RUBY);
}

const C_LANG: Case = Case {
    id: "c",
    tool: "cmake",
    source: "src/clamp.c",
    spec: "src/clamp.qed.c",
    model: None,
    function: "clamp",
    refactor: ("    if (x > hi) {", "    if (hi < x) {"),
    bug: ("        return hi;", "        return hi - 1;"),
    t4: true,
    ignore: "",
    install: &[],
};

#[test]
fn c_fixture() {
    e2e(&C_LANG);
}

const CPP: Case = Case {
    id: "cpp",
    tool: "cmake",
    source: "src/clamp.cpp",
    spec: "src/clamp.qed.cpp",
    model: None,
    function: "clamp",
    refactor: ("    if (x > hi) {", "    if (hi < x) {"),
    bug: ("        return hi;", "        return hi - 1;"),
    t4: false,
    ignore: "",
    install: &[],
};

#[test]
fn cpp_fixture() {
    e2e(&CPP);
}

const SCALA: Case = Case {
    id: "scala",
    tool: "sbt",
    source: "src/main/scala/shop/Pricing.scala",
    spec: "src/test/scala/shop/PricingQedSpec.scala",
    model: Some("src/main/scala/shop/Pricing.qed.dfy"),
    function: "Pricing.clamp",
    refactor: (
        "    if (x > hi) {\n      return hi\n    }\n    x",
        "    math.min(x, hi)",
    ),
    bug: ("      return hi\n", "      return hi - 1\n"),
    t4: false,
    ignore: "target/\nproject/target/\nproject/project/\n.bsp/",
    install: &[],
};

#[test]
fn scala_fixture() {
    e2e(&SCALA);
}

const SWIFT: Case = Case {
    id: "swift",
    tool: "swift",
    source: "Sources/Shop/Pricing.swift",
    spec: "Tests/ShopTests/Qed/PricingQedTests.swift",
    model: None,
    function: "Pricing.clamp",
    refactor: (
        "        if x > hi {\n            return hi\n        }\n        return x",
        "        return min(x, hi)",
    ),
    bug: ("            return hi\n", "            return hi - 1\n"),
    t4: false,
    ignore: ".build/",
    install: &[],
};

#[test]
fn swift_fixture() {
    e2e(&SWIFT);
}

const DART: Case = Case {
    id: "dart",
    tool: "dart",
    source: "lib/pricing.dart",
    spec: "test/qed/lib/pricing.qed.dart",
    model: None,
    function: "clamp",
    refactor: (
        "  if (x > hi) {\n    return hi;\n  }\n  return x;",
        "  return x > hi ? hi : x;",
    ),
    bug: ("    return hi;", "    return hi - 1;"),
    t4: false,
    ignore: ".dart_tool/",
    install: &[&["dart", "pub", "get"]],
};

#[test]
fn dart_fixture() {
    e2e(&DART);
}

const ELIXIR: Case = Case {
    id: "elixir",
    tool: "mix",
    source: "lib/shop/pricing.ex",
    spec: "test/qed/lib/shop/pricing_qed_test.exs",
    model: None,
    function: "Shop.Pricing.clamp",
    refactor: (
        "    cond do\n      x < lo -> lo\n      x > hi -> hi\n      true -> x\n    end",
        "    x |> max(lo) |> min(hi)",
    ),
    bug: ("      x > hi -> hi\n", "      x > hi -> hi - 1\n"),
    t4: false,
    ignore: "_build/\ndeps/",
    install: &[&["mix", "deps.get"]],
};

#[test]
fn elixir_fixture() {
    e2e(&ELIXIR);
}

/// A drafted spec fails on purpose until someone writes real properties, even
/// once a human approved it.
fn draft_is_refused(c: &Case, function: &str, edit: (&str, &str)) {
    let Some(repo) = setup(c) else { return };
    let (code, d) = repo.json(&["spec", "draft", "--function", function, "--file", c.source]);
    assert_eq!(code, 0, "{d:#}");
    let spec = d["specFile"].as_str().unwrap().to_string();
    assert_eq!(spec, c.spec, "{d:#}");
    let human = qedseal::crypto::keys::load_approval_key(
        &repo.home.path().join("keys"),
        "fixture passphrase",
    )
    .unwrap();
    qedseal::spec::approve::approve_signed(&repo.root, &spec, &human).unwrap();
    repo.edit(c.source, edit.0, edit.1);
    repo.commit("touch the function, with a drafted spec");
    let (_, v) = repo.run();
    let cl = claim(
        &v,
        &format!(
            "{}{function}",
            if c.function.contains('.') {
                c.function.rsplit_once('.').unwrap().0.to_string() + "."
            } else {
                String::new()
            }
        ),
    );
    assert_eq!(
        step(cl, "properties")["verdict"],
        "refused",
        "{}: {cl:#}",
        c.id
    );
    assert_eq!(v["verdict"], "refused", "{v:#}");
}

#[test]
fn go_draft_is_refused() {
    draft_is_refused(
        &GO,
        "Discount",
        (
            "\treturn cents - cents*p/100",
            "\treturn cents - (cents*p)/100",
        ),
    );
}

#[test]
fn ruby_draft_is_refused() {
    draft_is_refused(
        &RUBY,
        "discount",
        (
            "      cents - (cents * p / 100)",
            "      cents - ((cents * p) / 100)",
        ),
    );
}

/// Shipped code that ends the process with 0 must not pass for properties
/// that held.
#[test]
fn php_exit_is_never_accepted() {
    let Some(repo) = setup(&PHP) else { return };
    repo.edit(
        PHP.source,
        "            return $lo;",
        "            exit(0);",
    );
    repo.commit("exit instead of returning");
    let (code, v) = repo.run();
    let cl = claim(&v, PHP.function);
    assert_ne!(step(cl, "properties")["verdict"], "accepted", "{cl:#}");
    assert_ne!(v["verdict"], "accepted", "{v:#}");
    assert_ne!(code, 0, "{v:#}");
}

#[test]
fn ruby_exit_is_never_accepted() {
    let Some(repo) = setup(&RUBY) else { return };
    repo.edit(RUBY.source, "        return lo\n", "        exit(0)\n");
    repo.commit("exit instead of returning");
    let (_, v) = repo.run();
    let cl = claim(&v, RUBY.function);
    assert_ne!(step(cl, "properties")["verdict"], "accepted", "{cl:#}");
    assert_ne!(v["verdict"], "accepted", "{v:#}");
}

/// A crate inside a Cargo workspace: its properties really run there, and a
/// bug in it is refused.
#[test]
fn rust_workspace_member_is_checked() {
    let member = Case {
        source: "crates/shop/src/pricing.rs",
        spec: "crates/shop/src/pricing.qed.rs",
        model: None,
        t4: false,
        ..RUST
    };
    let Some(repo) = setup_with(&member, |root| {
        let to = root.join("crates/shop");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::rename(root.join("src"), to.join("src")).unwrap();
        let toml = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        std::fs::write(to.join("Cargo.toml"), toml.replace("[workspace]", "")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/shop\"]\n",
        )
        .unwrap();
        let spec = to.join("src/pricing.qed.rs");
        let text = std::fs::read_to_string(&spec).unwrap();
        std::fs::write(
            &spec,
            text.replace(" t4=clamp", "")
                .replace("// qedseal: t5", "// t5"),
        )
        .unwrap();
    }) else {
        return;
    };
    repo.edit(member.source, RUST.refactor.0, RUST.refactor.1);
    repo.commit("refactor clamp");
    let (_, v) = repo.run();
    let cl = claim(&v, "clamp");
    assert_eq!(step(cl, "properties")["verdict"], "accepted", "{cl:#}");
    assert_eq!(cl["tier"], "T2", "{cl:#}");
    git(&repo.root, &["checkout", "-q", "-b", "bug", &repo.base]);
    repo.edit(member.source, RUST.bug.0, RUST.bug.1);
    repo.commit("off by one");
    let (_, v) = repo.run();
    let cl = claim(&v, "clamp");
    assert_eq!(step(cl, "properties")["verdict"], "refused", "{cl:#}");
}

/// A C function that calls a helper in another file links against the
/// project's own library.
#[test]
fn c_helper_in_another_file_links() {
    let Some(repo) = setup_with(&C_LANG, |root| {
        std::fs::write(
            root.join("include/least.h"),
            "#pragma once\nint least(int a, int b);\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/least.c"),
            "#include \"least.h\"\n\nint least(int a, int b) { return a < b ? a : b; }\n",
        )
        .unwrap();
        let cmake = std::fs::read_to_string(root.join("CMakeLists.txt")).unwrap();
        std::fs::write(
            root.join("CMakeLists.txt"),
            cmake.replace("src/clamp.c)", "src/clamp.c src/least.c)"),
        )
        .unwrap();
    }) else {
        return;
    };
    repo.edit(
        C_LANG.source,
        "#include \"clamp.h\"\n",
        "#include \"clamp.h\"\n#include \"least.h\"\n",
    );
    repo.edit(
        C_LANG.source,
        "    if (x > hi) {\n        return hi;\n    }\n    return x;",
        "    return least(x, hi);",
    );
    repo.commit("use a helper");
    let (_, v) = repo.run();
    let cl = claim(&v, "clamp");
    assert_eq!(step(cl, "properties")["verdict"], "accepted", "{cl:#}");
}

/// CBMC treats exit() as the end of a path. Code that exits on one input in
/// four billion is still not proved.
#[test]
fn c_exit_is_not_proved() {
    let Some(repo) = setup(&C_LANG) else { return };
    repo.edit(
        C_LANG.source,
        "#include \"clamp.h\"\n",
        "#include \"clamp.h\"\n#include <stdlib.h>\n",
    );
    repo.edit(
        C_LANG.source,
        "int clamp(int x, int lo, int hi) {\n",
        "int clamp(int x, int lo, int hi) {\n    if (x == 123456789) {\n        exit(0);\n    }\n",
    );
    let cfg = repo.root.join("qedseal.config.json");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["settings"]["mutationThreshold"] = 0.into();
    std::fs::write(&cfg, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    repo.commit("exit on a rare input");
    let (_, v) = repo.run();
    let cl = claim(&v, "clamp");
    let t4 = step(cl, "cbmc");
    assert_eq!(t4["verdict"], "refused", "{cl:#}");
    assert!(t4["summary"].as_str().unwrap().contains("exit"), "{t4:#}");
}

/// A function specified in the second Properties object of a spec file is
/// checked by that object, not by the first one passing.
#[test]
fn scala_second_properties_object_is_checked() {
    let Some(repo) = setup_with(&SCALA, |root| {
        let spec = root.join(SCALA.spec);
        let text = std::fs::read_to_string(&spec).unwrap();
        std::fs::write(
            &spec,
            text + "\nobject DiscountQedSpec extends Properties(\"Discount\") {\n  // qedseal: property discount \"never above the price\"\n  property(\"never above the price\") = forAll(Gen.choose(1, 1000), Gen.choose(1, 100)) { (c, p) =>\n    Pricing.discount(c, p) <= c\n  }\n}\n",
        )
        .unwrap();
    }) else {
        return;
    };
    repo.edit(
        SCALA.source,
        "    cents - cents * p / 100",
        "    cents + cents * p / 100 + 1",
    );
    repo.commit("break discount");
    let (_, v) = repo.run();
    let cl = claim(&v, "Pricing.discount");
    assert_eq!(step(cl, "properties")["verdict"], "refused", "{cl:#}");
}

/// A build told to ignore test failures exits 0. The report still says the
/// property failed.
#[test]
fn java_ignored_failures_are_not_a_pass() {
    let Some(repo) = setup_with(&JAVA, |root| {
        let pom = root.join("pom.xml");
        let text = std::fs::read_to_string(&pom).unwrap();
        std::fs::write(
            &pom,
            text.replace(
                "    <maven.compiler.release>",
                "    <maven.test.failure.ignore>true</maven.test.failure.ignore>\n    <maven.compiler.release>",
            ),
        )
        .unwrap();
    }) else {
        return;
    };
    repo.edit(JAVA.source, JAVA.bug.0, JAVA.bug.1);
    repo.commit("off by one");
    let (_, v) = repo.run();
    let cl = claim(&v, JAVA.function);
    assert_ne!(step(cl, "properties")["verdict"], "accepted", "{cl:#}");
    assert_ne!(v["verdict"], "accepted", "{v:#}");
}

/// The same seed gives the same mutation score, though Mix compares
/// timestamps by the second. `cond`'s `true` clause has to be killed each time.
#[test]
fn elixir_mutation_scores_are_stable() {
    let Some(repo) = setup(&ELIXIR) else { return };
    repo.edit(ELIXIR.source, "      true -> x\n", "      true -> x + 0\n");
    repo.commit("touch clamp");
    let scores: Vec<Value> = (0..3)
        .map(|_| {
            let (_, v) = repo.run();
            step(claim(&v, ELIXIR.function), "mutation")["details"].clone()
        })
        .collect();
    assert_eq!(scores[0], scores[1]);
    assert_eq!(scores[1], scores[2]);
    assert_ne!(scores[0]["killed"], 0, "{:#}", scores[0]);
}

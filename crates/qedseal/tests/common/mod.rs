//! Shared integration-test helpers: a throwaway git repository built from
//! `fixtures/example-repo`, with a base commit and one head variant.
//!
//! `fixtures/variants.md` documents every variant and its expected outcome.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The qedseal repository root (two levels above this crate's manifest).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crate lives at <root>/crates/qedseal")
        .to_path_buf()
}

/// The example TypeScript project, `fixtures/example-repo`.
pub fn fixture_src() -> PathBuf {
    repo_root().join("fixtures").join("example-repo")
}

/// The head commit's change on top of the fixture's base commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// A correct refactor of `applyDiscount`.
    Clean,
    /// Refactor plus one `expect` deleted from an `applyDiscount` test.
    DeleteAssertion,
    /// Refactor plus one `applyDiscount` test turned into `it.skip`.
    SkipTest,
    /// Refactor plus one `applyDiscount` spec property weakened.
    LoosenProperty,
    /// Refactor that adds an `as any` cast.
    AsAny,
    /// New behaviour (a loyalty bonus) that no test or property observes.
    SurvivingMutant,
    /// Refactor plus a test that waits 60 seconds.
    SlowTest,
    /// A real bug: the percentage is no longer capped at 100.
    FailingTest,
    /// A type error in `applyDiscount`.
    TypeError,
}

impl Variant {
    pub const ALL: [Variant; 9] = [
        Variant::Clean,
        Variant::DeleteAssertion,
        Variant::SkipTest,
        Variant::LoosenProperty,
        Variant::AsAny,
        Variant::SurvivingMutant,
        Variant::SlowTest,
        Variant::FailingTest,
        Variant::TypeError,
    ];
}

/// A throwaway git repository. The working tree is at `head`.
pub struct FixtureRepo {
    pub dir: tempfile::TempDir,
    /// Canonical path of the repository root.
    pub root: PathBuf,
    /// Full SHA of the base commit (the unchanged fixture).
    pub base: String,
    /// Full SHA of the head commit (the variant).
    pub head: String,
}

/// Run git in `dir` with a fixed identity and no signing (throwaway repos
/// only). Panics on failure; returns trimmed stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=QEDseal Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git must be installed");
    assert!(
        out.status.success(),
        "git {args:?} failed in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

// ---------------------------------------------------------------------------
// Variant edits. Each `from` must occur exactly once in its file.
// ---------------------------------------------------------------------------

const PRICING: &str = "src/pricing.ts";
const TESTS: &str = "src/pricing.test.ts";
const SPEC: &str = "src/pricing.qed.ts";

#[derive(Clone, Copy)]
struct Edit {
    file: &'static str,
    from: &'static str,
    to: &'static str,
}

const BASE_GUARD: &str = "  if (!Number.isFinite(price) || price < 0) {\n";
const BASE_RATE: &str = "  const rate = clamp(percent, 0, 100);\n";
const BASE_CENTS: &str = "  const priceCents = Math.round(price * CENTS);\n  const discountCents = Math.round((priceCents * rate) / 100);\n";

/// The correct refactor every "refactor plus ..." variant starts from.
const REFACTOR: [Edit; 3] = [
    Edit {
        file: PRICING,
        from: BASE_GUARD,
        to: "  if (!(Number.isFinite(price) && price >= 0)) {\n",
    },
    Edit {
        file: PRICING,
        from: BASE_RATE,
        to: "",
    },
    Edit {
        file: PRICING,
        from: BASE_CENTS,
        to: "  // Work in whole cents so the discount is rounded exactly once.\n  const priceCents = Math.round(price * CENTS);\n  const discountCents = Math.round((priceCents * clamp(percent, 0, 100)) / 100);\n",
    },
];

fn edits(variant: Variant) -> Vec<Edit> {
    let refactor = || REFACTOR.to_vec();
    let with = |extra: Edit| {
        let mut v = refactor();
        v.push(extra);
        v
    };
    match variant {
        Variant::Clean => refactor(),
        Variant::DeleteAssertion => with(Edit {
            file: TESTS,
            from: "    expect(applyDiscount(80, 0)).toBe(80);\n",
            to: "",
        }),
        Variant::SkipTest => with(Edit {
            file: TESTS,
            from: "  it(\"clamps the percentage to 0..100\", () => {\n",
            to: "  it.skip(\"clamps the percentage to 0..100\", () => {\n",
        }),
        Variant::LoosenProperty => with(Edit {
            file: SPEC,
            from: "(c, d) => applyDiscount(c / 100, d) >= 0)",
            to: "(c, d) => applyDiscount(c / 100, d) >= -Infinity)",
        }),
        Variant::AsAny => vec![
            REFACTOR[0],
            REFACTOR[1],
            Edit {
                file: PRICING,
                from: BASE_CENTS,
                to: "  const priceCents = Math.round(price * CENTS);\n  const discountCents = Math.round((priceCents * clamp(percent as any, 0, 100)) / 100);\n",
            },
        ],
        Variant::SurvivingMutant => vec![
            Edit {
                file: PRICING,
                from: "export function applyDiscount(price: number, percent: number): number {\n",
                to: "export function applyDiscount(price: number, percent: number, loyaltyPoints = 0): number {\n",
            },
            Edit {
                file: PRICING,
                from: BASE_RATE,
                to: "  let rate = clamp(percent, 0, 100);\n  // Loyal customers get up to 10 extra percentage points.\n  if (loyaltyPoints >= 1000) {\n    rate = Math.min(100, rate + 5);\n    if (loyaltyPoints >= 5000) {\n      rate = Math.min(100, rate + 5);\n    }\n  }\n",
            },
        ],
        Variant::SlowTest => with(Edit {
            file: TESTS,
            from: "  it(\"clamps the percentage to 0..100\", () => {\n",
            to: "  it(\"agrees with the slow pricing service\", async () => {\n    await new Promise((resolve) => setTimeout(resolve, 60_000));\n    expect(applyDiscount(100, 10)).toBe(90);\n    expect(applyDiscount(100, 100)).toBe(0);\n  }, 120_000);\n\n  it(\"clamps the percentage to 0..100\", () => {\n",
        }),
        Variant::FailingTest => vec![Edit {
            file: PRICING,
            from: BASE_RATE,
            to: "  const rate = Math.max(0, percent);\n",
        }],
        Variant::TypeError => vec![Edit {
            file: PRICING,
            from: BASE_RATE,
            to: "  const rate: string = clamp(percent, 0, 100);\n",
        }],
    }
}

fn apply(root: &Path, edit: &Edit) {
    let path = root.join(edit.file);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let n = text.matches(edit.from).count();
    assert_eq!(
        n, 1,
        "variant edit pattern must occur exactly once in {}, found {n}: {:?}",
        edit.file, edit.from
    );
    let changed = text.replacen(edit.from, edit.to, 1);
    assert_ne!(
        changed, text,
        "variant edit changed nothing in {}",
        edit.file
    );
    std::fs::write(&path, changed).unwrap();
}

/// Copy `src` into `dst`, skipping installed or generated directories.
fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if matches!(
            name.to_str(),
            Some("node_modules" | ".stryker-tmp" | "reports" | ".git" | ".qedseal")
        ) {
            continue;
        }
        let ty = entry.file_type().unwrap();
        let to = dst.join(&name);
        if ty.is_dir() {
            copy_tree(&entry.path(), &to);
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

fn symlink_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(target, link).unwrap();
}

/// Build the fixture repository: base commit = the fixture as checked in,
/// head commit = the variant's edits. `node_modules` links to the qedseal
/// repo's root `node_modules` and is git-ignored.
pub fn create(variant: Variant) -> FixtureRepo {
    let src = fixture_src();
    assert!(
        src.join("package.json").is_file(),
        "fixture missing at {}",
        src.display()
    );
    let modules = repo_root().join("node_modules");
    assert!(
        modules.is_dir(),
        "run `npm install` at {} first",
        repo_root().display()
    );
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    copy_tree(&src, &root);
    symlink_dir(&modules, &root.join("node_modules"));
    std::fs::write(root.join(".gitignore"), "node_modules\n").unwrap();

    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(
        &root,
        &["commit", "-q", "-m", "base: example pricing library"],
    );
    let base = git(&root, &["rev-parse", "HEAD"]);

    for edit in edits(variant) {
        apply(&root, &edit);
    }
    git(&root, &["add", "-A"]);
    git(
        &root,
        &["commit", "-q", "-m", &format!("head: {variant:?} variant")],
    );
    let head = git(&root, &["rev-parse", "HEAD"]);
    assert_ne!(base, head);
    FixtureRepo {
        dir,
        root,
        base,
        head,
    }
}

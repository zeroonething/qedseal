//! A temporary copy of the repository for spec runs and mutants, so nothing
//! QEDseal places or mutates ever touches the developer's files.

use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

/// Never copied: version control and QEDseal's own state.
const NEVER: &[&str] = &[".git", ".qedseal"];

/// Build output and caches the build tool recreates, left out unless git
/// tracks files under them (a source folder can be called `build` too).
/// Dependency folders a build needs offline (`vendor`, `deps`, `.dart_tool`,
/// `_build`) are kept. SwiftPM's `.build` holds absolute paths, so a copy of
/// it breaks the build; packages come back from SwiftPM's own cache.
const SKIP: &[&str] = &[
    ".build",
    "target",
    "node_modules",
    ".gradle",
    "build",
    ".idea",
    ".vscode",
    ".bsp",
    ".metals",
    ".bloop",
    "TestResults",
    "mutants.out",
];

pub struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    /// Copy `root` into a fresh temporary directory.
    pub fn copy(root: &Path) -> io::Result<Workspace> {
        let dir = tempfile::Builder::new().prefix("qedseal-ws-").tempdir()?;
        copy_tree(root, dir.path(), root, &tracked_dirs(root))?;
        Ok(Workspace { dir })
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn join(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }
}

/// Does this directory hold a .NET project (whose `bin` and `obj` are output)?
fn dotnet_project_dir(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|rd| {
        rd.flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.ends_with(".csproj") || n.ends_with(".fsproj") || n.ends_with(".vbproj")
        })
    })
}

/// Every directory (repo-relative) that holds a file git tracks.
fn tracked_dirs(root: &Path) -> HashSet<PathBuf> {
    let files =
        crate::scope::git::git(root, &["-c", "core.quotepath=off", "ls-files"]).unwrap_or_default();
    let mut out = HashSet::new();
    for f in files.lines() {
        let mut dir = Path::new(f).parent();
        while let Some(d) = dir {
            if d.as_os_str().is_empty() || !out.insert(d.to_path_buf()) {
                break;
            }
            dir = d.parent();
        }
    }
    out
}

fn copy_tree(from: &Path, to: &Path, root: &Path, tracked: &HashSet<PathBuf>) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    let dotnet = dotnet_project_dir(from);
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        let ty = entry.file_type()?;
        if ty.is_dir() {
            let output = SKIP.contains(&name_s.as_ref())
                || (from == root && name_s == "out")
                || (dotnet && matches!(name_s.as_ref(), "bin" | "obj"));
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap_or(&path);
            if NEVER.contains(&name_s.as_ref()) || (output && !tracked.contains(rel)) {
                continue;
            }
        }
        let dest = to.join(&name);
        if ty.is_symlink() {
            let target = std::fs::read_link(entry.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &dest)?;
            #[cfg(not(unix))]
            {
                let _ = target;
            }
        } else if ty.is_dir() {
            copy_tree(&entry.path(), &dest, root, tracked)?;
        } else {
            std::fs::copy(entry.path(), &dest)?;
            // A copy can keep the source's old timestamp (it does on macOS).
            // Build tools compare timestamps, and with a build cache shared
            // between workspaces an old one would let them reuse a binary
            // built from another workspace's mutant.
            File::open(&dest)?.set_modified(SystemTime::now())?;
        }
    }
    Ok(())
}

/// A stable per-repository cache directory under the system temp dir, for
/// build output worth keeping between runs (Rust's target directory).
pub fn cache_dir(root: &Path, what: &str) -> PathBuf {
    let key = crate::core::syntax::sha256_hex(root.display().to_string());
    std::env::temp_dir()
        .join("qedseal-cache")
        .join(format!("{what}-{}", &key[..16]))
}

/// [`cache_dir`], held by this process alone: when another QEDseal run on the
/// same repository has it, a private one that [`release_cache`] removes. Two
/// runs sharing a build directory could run each other's mutants.
pub fn exclusive_cache_dir(root: &Path, what: &str) -> PathBuf {
    HELD.get_or_init(|| {
        let shared = cache_dir(root, what);
        let _ = std::fs::create_dir_all(&shared);
        if let Ok(lock) = File::create(shared.join(".qedseal-lock"))
            && lock.try_lock().is_ok()
        {
            return (shared, Some(lock));
        }
        let own = cache_dir(root, &format!("{what}-{}", std::process::id()));
        (own, None)
    })
    .0
    .clone()
}

static HELD: OnceLock<(PathBuf, Option<File>)> = OnceLock::new();

/// Remove a private cache directory when the adapter exits.
pub fn release_cache() {
    if let Some((dir, None)) = HELD.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_folders_named_like_output_are_copied() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (f, t) in [
            ("src/build/mod.rs", "tracked"),
            ("build/out.o", "output"),
            (".build/x.swiftmodule", "output"),
            ("vendor/bin/tool", "dependency"),
        ] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(root)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        git(&["init", "-q"]);
        git(&["add", "src"]);
        let old = SystemTime::now() - std::time::Duration::from_secs(86_400);
        File::open(root.join("src/build/mod.rs"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        let ws = Workspace::copy(root).unwrap();
        assert!(ws.join("src/build/mod.rs").exists());
        assert!(ws.join("vendor/bin/tool").exists());
        assert!(!ws.join("build").exists());
        assert!(!ws.join(".build").exists());
        assert!(!ws.join(".git").exists());
        let copied = std::fs::metadata(ws.join("src/build/mod.rs"))
            .unwrap()
            .modified()
            .unwrap();
        assert!(
            copied > old + std::time::Duration::from_secs(80_000),
            "fresh timestamp"
        );
    }
}

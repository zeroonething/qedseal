//! A temporary copy of the repository for spec runs and mutants, so nothing
//! QEDseal places or mutates ever touches the developer's files.

use std::io;
use std::path::{Path, PathBuf};

/// Directories left out of the copy: version control, build output and
/// caches that the build tool recreates. Dependency folders a build needs
/// offline (`vendor`, `deps`, `.dart_tool`, `.build`, `_build`) are kept.
const SKIP: &[&str] = &[
    ".git",
    ".qedseal",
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
        copy_tree(root, dir.path(), true)?;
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

fn copy_tree(from: &Path, to: &Path, top: bool) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    let dotnet = dotnet_project_dir(from);
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        let ty = entry.file_type()?;
        if ty.is_dir()
            && (SKIP.contains(&name_s.as_ref())
                || (top && name_s == "out")
                || (dotnet && matches!(name_s.as_ref(), "bin" | "obj")))
        {
            continue;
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
            copy_tree(&entry.path(), &dest, false)?;
        } else {
            std::fs::copy(entry.path(), &dest)?;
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

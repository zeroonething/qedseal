//! Which adapter `qedseal init` sets up for a project, and the Python defaults.

use qedseal::core::config::QedConfig;

fn project(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for f in files {
        std::fs::write(dir.path().join(f), "").unwrap();
    }
    dir
}

#[test]
fn python_projects_get_the_python_adapter() {
    for marker in [
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "requirements.txt",
    ] {
        let d = project(&[marker]);
        assert_eq!(
            QedConfig::default_for(d.path()).adapter.id,
            "python",
            "{marker}"
        );
    }
    // A Python backend with a TypeScript frontend stays TypeScript unless asked.
    let d = project(&["pyproject.toml", "package.json"]);
    assert_eq!(QedConfig::default_for(d.path()).adapter.id, "typescript");
    let d = project(&[]);
    assert_eq!(QedConfig::default_for(d.path()).adapter.id, "typescript");
}

#[test]
fn python_commands_follow_the_environment_manager() {
    let py = if cfg!(windows) { "python" } else { "python3" };
    let d = project(&["pyproject.toml", "uv.lock"]);
    let c = QedConfig::python_default(d.path());
    assert_eq!(
        c.adapter.command,
        [
            "uv",
            "run",
            "--frozen",
            "python",
            "-P",
            "-m",
            "qedseal_python"
        ]
    );
    assert_eq!(c.verify.install_command, ["uv", "sync", "--frozen"]);

    let d = project(&["pyproject.toml", "poetry.lock"]);
    let c = QedConfig::python_default(d.path());
    assert_eq!(
        c.adapter.command,
        ["poetry", "run", "python", "-P", "-m", "qedseal_python"]
    );
    assert_eq!(c.verify.install_command, ["poetry", "install"]);

    let d = project(&["requirements.txt"]);
    let c = QedConfig::python_default(d.path());
    assert_eq!(c.adapter.command, [py, "-P", "-m", "qedseal_python"]);
    assert_eq!(
        c.verify.install_command,
        [py, "-m", "pip", "install", "-r", "requirements.txt"]
    );

    let d = project(&["pyproject.toml"]);
    let c = QedConfig::python_default(d.path());
    assert_eq!(
        c.verify.install_command,
        [py, "-m", "pip", "install", "-e", "."]
    );
    assert_eq!(c.settings, QedConfig::typescript_default().settings);
}

#[test]
fn for_adapter_knows_the_shipped_adapters() {
    let d = project(&[]);
    assert_eq!(
        QedConfig::for_adapter("python", d.path())
            .unwrap()
            .adapter
            .id,
        "python"
    );
    assert_eq!(
        QedConfig::for_adapter("typescript", d.path())
            .unwrap()
            .adapter
            .id,
        "typescript"
    );
    assert!(QedConfig::for_adapter("cobol", d.path()).is_none());
}

//! `qedseal.config.json`: language-neutral settings plus an opaque block the
//! adapter owns.

use super::errors::{ErrorKind, QedError, QedResult};
use super::syntax::Lang;
use super::types::RunSettings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "qedseal.config.json";
/// Repo-local state: approvals and receipts live here and are committed.
pub const STATE_DIR: &str = ".qedseal";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyRole {
    /// Machine key that signs receipts. Agents may use it.
    Receipt,
    /// Human key that signs spec approvals. Passphrase-protected, TTY only.
    Approval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedKey {
    pub keyid: String,
    pub role: KeyRole,
    pub public_key_pem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

/// A keyless (Sigstore) signer trusted to sign receipts: the certificate's
/// OIDC issuer and identity. An identity without `@` is a workflow trusted at
/// any ref, e.g. `https://github.com/o/r/.github/workflows/qedseal.yml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedIdentity {
    pub role: KeyRole,
    pub issuer: String,
    pub identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterConfig {
    /// Adapter id recorded in receipts, e.g. "typescript".
    pub id: String,
    /// The adapter process to spawn, run from the repo root. Any program that
    /// speaks docs/adapter-protocol.md works here.
    pub command: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyConfig {
    /// Run in a fresh checkout before re-running claims, e.g. ["npm", "ci"].
    pub install_command: Vec<String>,
}

/// How the core runs Dafny for T5. Absent from the config means the defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DafnyConfig {
    #[serde(default = "default_dafny_command")]
    pub command: Vec<String>,
    /// Seconds Dafny may spend on each verification task (`--verification-time-limit`).
    #[serde(default = "default_dafny_time_limit")]
    pub time_limit_s: u32,
}

fn default_dafny_command() -> Vec<String> {
    vec!["dafny".into()]
}

fn default_dafny_time_limit() -> u32 {
    30
}

impl Default for DafnyConfig {
    fn default() -> Self {
        DafnyConfig {
            command: default_dafny_command(),
            time_limit_s: default_dafny_time_limit(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QedConfig {
    pub version: u32,
    pub adapter: AdapterConfig,
    /// Default base ref for change scoping.
    pub base_ref: String,
    #[serde(default)]
    pub settings: RunSettings,
    #[serde(default)]
    pub trusted_keys: Vec<TrustedKey>,
    /// Sigstore identities trusted to sign receipts (CI workflows).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_identities: Vec<TrustedIdentity>,
    pub verify: VerifyConfig,
    /// Opaque settings passed to the adapter unchanged (e.g. tsconfig, testCommand).
    #[serde(default)]
    pub adapter_config: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dafny: Option<DafnyConfig>,
}

impl QedConfig {
    pub fn typescript_default() -> Self {
        QedConfig {
            version: 1,
            adapter: AdapterConfig {
                id: "typescript".into(),
                command: vec![
                    "node".into(),
                    "node_modules/@qedseal/typescript/dist/main.js".into(),
                ],
            },
            base_ref: "main".into(),
            settings: RunSettings::default(),
            trusted_keys: Vec::new(),
            trusted_identities: Vec::new(),
            verify: VerifyConfig {
                install_command: vec!["npm".into(), "ci".into()],
            },
            adapter_config: serde_json::json!({}),
            dafny: None,
        }
    }

    /// The Python adapter (`qedseal-python`), run with the project's own
    /// interpreter: through `uv run` or `poetry run` when the project locks its
    /// environment with them, otherwise the `python3` on PATH (an activated
    /// virtualenv or CI's setup-python). `-P` keeps project files such as a
    /// local `json.py` from shadowing the standard library inside the adapter.
    pub fn python_default(root: &Path) -> Self {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let adapter = ["python", "-P", "-m", "qedseal_python"];
        let (runner, install): (Vec<&str>, Vec<String>) = if root.join("uv.lock").exists() {
            (
                vec!["uv", "run", "--frozen"],
                vec!["uv".into(), "sync".into(), "--frozen".into()],
            )
        } else if root.join("poetry.lock").exists() {
            (
                vec!["poetry", "run"],
                vec!["poetry".into(), "install".into()],
            )
        } else {
            let install = if root.join("requirements.txt").exists() {
                vec!["-m", "pip", "install", "-r", "requirements.txt"]
            } else {
                vec!["-m", "pip", "install", "-e", "."]
            };
            (
                Vec::new(),
                std::iter::once(python)
                    .chain(install)
                    .map(String::from)
                    .collect(),
            )
        };
        let mut command: Vec<String> = runner.into_iter().map(String::from).collect();
        if command.is_empty() {
            command.push(python.into());
        } else {
            command.push(adapter[0].into());
        }
        command.extend(adapter[1..].iter().map(|s| s.to_string()));
        QedConfig {
            adapter: AdapterConfig {
                id: "python".into(),
                command,
            },
            verify: VerifyConfig {
                install_command: install,
            },
            ..Self::typescript_default()
        }
    }

    /// A language served by an adapter built into the `qedseal` binary:
    /// `qedseal adapter <id>`, and the command that fetches the project's
    /// dependencies in a fresh checkout before `qedseal verify` re-runs claims.
    pub fn native_default(lang: Lang, root: &Path) -> Self {
        let has = |f: &str| root.join(f).exists();
        let install: &[&str] = match lang {
            Lang::Go => &["go", "mod", "download"],
            Lang::Rust => &["cargo", "fetch"],
            Lang::Java | Lang::Kotlin if has("pom.xml") => {
                &["mvn", "-q", "-B", "dependency:resolve"]
            }
            Lang::Java | Lang::Kotlin if has("gradlew") => {
                &["./gradlew", "--quiet", "dependencies"]
            }
            Lang::Java | Lang::Kotlin => &["gradle", "--quiet", "dependencies"],
            Lang::Scala => &["sbt", "-batch", "update"],
            Lang::CSharp => &["dotnet", "restore"],
            Lang::Php => &["composer", "install", "--no-interaction"],
            Lang::Ruby => &["bundle", "install"],
            Lang::Swift => &["swift", "package", "resolve"],
            Lang::Dart
                if has("pubspec.yaml")
                    && std::fs::read_to_string(root.join("pubspec.yaml"))
                        .is_ok_and(|t| t.contains("flutter:")) =>
            {
                &["flutter", "pub", "get"]
            }
            Lang::Dart => &["dart", "pub", "get"],
            Lang::Elixir => &["mix", "deps.get"],
            _ => &[],
        };
        QedConfig {
            adapter: AdapterConfig {
                id: lang.id().into(),
                command: vec!["qedseal".into(), "adapter".into(), lang.id().into()],
            },
            verify: VerifyConfig {
                install_command: install.iter().map(|s| s.to_string()).collect(),
            },
            ..Self::typescript_default()
        }
    }

    /// The default config for an adapter id QEDseal ships.
    pub fn for_adapter(id: &str, root: &Path) -> Option<Self> {
        match id {
            "typescript" => Some(Self::typescript_default()),
            "python" => Some(Self::python_default(root)),
            other => Lang::from_id(other)
                .filter(|l| l.is_native())
                .map(|l| Self::native_default(l, root)),
        }
    }

    /// The language a project is written in, by its build files, for the
    /// languages built-in adapters serve. `None` leaves the choice to the
    /// TypeScript/Python rule.
    pub fn native_language(root: &Path) -> Option<Lang> {
        let has = |f: &str| root.join(f).exists();
        let any_ext = |exts: &[&str]| {
            std::fs::read_dir(root).is_ok_and(|rd| {
                rd.flatten().any(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    exts.iter().any(|x| n.ends_with(x))
                })
            })
        };
        let tree_has = |dir: &str| root.join(dir).is_dir();
        if has("go.mod") {
            return Some(Lang::Go);
        }
        if has("Cargo.toml") {
            return Some(Lang::Rust);
        }
        if has("build.sbt") {
            return Some(Lang::Scala);
        }
        if has("pom.xml")
            || has("build.gradle")
            || has("build.gradle.kts")
            || has("settings.gradle")
            || has("settings.gradle.kts")
        {
            let kotlin = tree_has("src/main/kotlin")
                || std::fs::read_to_string(root.join("build.gradle.kts"))
                    .is_ok_and(|t| t.contains("kotlin("))
                || std::fs::read_to_string(root.join("pom.xml"))
                    .is_ok_and(|t| t.contains("kotlin-maven-plugin"));
            return Some(if kotlin && !tree_has("src/main/java") {
                Lang::Kotlin
            } else {
                Lang::Java
            });
        }
        if any_ext(&[".csproj", ".sln", ".slnx"]) || has("Directory.Build.props") {
            return Some(Lang::CSharp);
        }
        if has("Package.swift") {
            return Some(Lang::Swift);
        }
        if has("pubspec.yaml") {
            return Some(Lang::Dart);
        }
        if has("mix.exs") {
            return Some(Lang::Elixir);
        }
        if has("composer.json") {
            return Some(Lang::Php);
        }
        if has("Gemfile") || any_ext(&[".gemspec"]) {
            return Some(Lang::Ruby);
        }
        if has("CMakeLists.txt") || has("Makefile") || has("meson.build") {
            let cpp = ["src", "."].iter().any(|d| {
                std::fs::read_dir(root.join(d)).is_ok_and(|rd| {
                    rd.flatten().any(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        [".cpp", ".cc", ".cxx", ".hpp"]
                            .iter()
                            .any(|x| n.ends_with(x))
                    })
                })
            });
            return Some(if cpp { Lang::Cpp } else { Lang::C });
        }
        None
    }

    /// The default config for a project, by its files: a built-in adapter's
    /// language when its build file is there (go.mod, Cargo.toml, pom.xml,
    /// build.gradle, *.csproj, composer.json, Gemfile, CMakeLists.txt,
    /// build.sbt, Package.swift, pubspec.yaml, mix.exs), else Python when it has
    /// Python project files and no `tsconfig.json`/`package.json`, TypeScript
    /// otherwise. `qedseal init --adapter` overrides the choice.
    pub fn default_for(root: &Path) -> Self {
        if let Some(lang) = Self::native_language(root) {
            return Self::native_default(lang, root);
        }
        let has = |f: &str| root.join(f).exists();
        let python = [
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "requirements.txt",
        ]
        .iter()
        .any(|f| has(f));
        if python && !has("tsconfig.json") && !has("package.json") {
            Self::python_default(root)
        } else {
            Self::typescript_default()
        }
    }

    /// Dafny settings, with defaults when the config has none.
    pub fn dafny(&self) -> DafnyConfig {
        self.dafny.clone().unwrap_or_default()
    }

    pub fn trusted(&self, role: KeyRole) -> impl Iterator<Item = &TrustedKey> {
        self.trusted_keys.iter().filter(move |k| k.role == role)
    }
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join(CONFIG_FILE)
}

pub fn load_config(root: &Path) -> QedResult<QedConfig> {
    let path = config_path(root);
    let text = std::fs::read_to_string(&path).map_err(|_| {
        QedError::new(
            ErrorKind::NotInitialized,
            format!("no {CONFIG_FILE} in {}", root.display()),
        )
        .next("qedseal init")
    })?;
    let config: QedConfig = serde_json::from_str(&text).map_err(|e| {
        QedError::new(ErrorKind::Usage, format!("{CONFIG_FILE} is invalid: {e}"))
            .at(CONFIG_FILE, None)
    })?;
    if config.version != 1 {
        return Err(QedError::new(
            ErrorKind::Usage,
            format!("{CONFIG_FILE} has unsupported version {}", config.version),
        )
        .at(CONFIG_FILE, None));
    }
    Ok(config)
}

pub fn save_config(root: &Path, config: &QedConfig) -> QedResult<()> {
    let text = serde_json::to_string_pretty(config)? + "\n";
    std::fs::write(config_path(root), text)?;
    Ok(())
}

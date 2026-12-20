//! A closed set of error kinds. Agents branch on `kind`, never on message text.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    Usage,
    NotInitialized,
    NotAGitRepo,
    GitRefNotFound,
    UnsupportedProject,
    AdapterFailed,
    SpecNotFound,
    SpecInvalid,
    ApprovalRequiresTty,
    ApprovalFailed,
    KeyNotFound,
    ReceiptInvalid,
    SignatureInvalid,
    DigestMismatch,
    UntrustedSigner,
    ToolMissing,
    SigningFailed,
    NotImplemented,
    Io,
    Internal,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Usage => "usage",
            ErrorKind::NotInitialized => "not-initialized",
            ErrorKind::NotAGitRepo => "not-a-git-repo",
            ErrorKind::GitRefNotFound => "git-ref-not-found",
            ErrorKind::UnsupportedProject => "unsupported-project",
            ErrorKind::AdapterFailed => "adapter-failed",
            ErrorKind::SpecNotFound => "spec-not-found",
            ErrorKind::SpecInvalid => "spec-invalid",
            ErrorKind::ApprovalRequiresTty => "approval-requires-tty",
            ErrorKind::ApprovalFailed => "approval-failed",
            ErrorKind::KeyNotFound => "key-not-found",
            ErrorKind::ReceiptInvalid => "receipt-invalid",
            ErrorKind::SignatureInvalid => "signature-invalid",
            ErrorKind::DigestMismatch => "digest-mismatch",
            ErrorKind::UntrustedSigner => "untrusted-signer",
            ErrorKind::ToolMissing => "tool-missing",
            ErrorKind::SigningFailed => "signing-failed",
            ErrorKind::NotImplemented => "not-implemented",
            ErrorKind::Io => "io",
            ErrorKind::Internal => "internal",
        }
    }

    /// Exit code when this error ends a command: usage 2; a receipt that fails
    /// its checks is a refusal (1); anything else kept QEDseal from telling (3).
    pub fn exit_code(self) -> i32 {
        match self {
            ErrorKind::Usage => 2,
            ErrorKind::SignatureInvalid
            | ErrorKind::DigestMismatch
            | ErrorKind::UntrustedSigner
            | ErrorKind::ReceiptInvalid => 1,
            _ => 3,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct QedError {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// The next command a human or agent should run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl QedError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        QedError {
            kind,
            message: message.into(),
            file: None,
            line: None,
            next: None,
        }
    }

    pub fn at(mut self, file: impl Into<String>, line: Option<u32>) -> Self {
        self.file = Some(file.into());
        self.line = line;
        self
    }

    pub fn next(mut self, next: impl Into<String>) -> Self {
        self.next = Some(next.into());
        self
    }
}

impl std::fmt::Display for QedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = &self.file {
            match self.line {
                Some(line) => write!(f, "{file}:{line}: ")?,
                None => write!(f, "{file}: ")?,
            }
        }
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for QedError {}

impl From<std::io::Error> for QedError {
    fn from(e: std::io::Error) -> Self {
        QedError::new(ErrorKind::Io, e.to_string())
    }
}

impl From<serde_json::Error> for QedError {
    fn from(e: serde_json::Error) -> Self {
        QedError::new(ErrorKind::Internal, format!("JSON: {e}"))
    }
}

pub type QedResult<T> = Result<T, QedError>;

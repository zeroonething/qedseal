//! Public receipts: a repository keeps its published receipts and an index of
//! them on an orphan branch (`qedseal-receipts`), so anyone can look them up by
//! owner/repo without a server (docs/receipt-registry.md).

pub mod fetch;
pub mod index;
pub mod publish;

pub use index::{INDEX_SCHEMA, IndexClaim, IndexEntry, IndexSigner, ReceiptIndex};
pub use publish::{Published, publish_receipt};

/// The branch that holds published receipts.
pub const RECEIPTS_BRANCH: &str = "qedseal-receipts";
/// The index file at the root of that branch.
pub const INDEX_FILE: &str = "index.json";

/// Where a receipt for `commit` lives on the receipts branch.
pub fn receipt_path_on_branch(commit: &str) -> String {
    format!("receipts/{commit}.json")
}

/// The hosted viewer (GitHub Pages; static, reads public data only).
pub const VIEWER_URL: &str = "https://zeroonething.github.io/qedseal/";

/// The hosted viewer's page for a repository, or one of its receipts.
pub fn viewer_url(slug: &str, commit: Option<&str>) -> String {
    match commit {
        Some(c) => format!("{VIEWER_URL}#/{slug}/{c}"),
        None => format!("{VIEWER_URL}#/{slug}"),
    }
}

/// `owner/repo` of a GitHub remote URL (https or ssh), if it is one.
pub fn github_slug(remote: &str) -> Option<String> {
    let rest = remote
        .strip_prefix("https://github.com/")
        .or_else(|| remote.strip_prefix("http://github.com/"))
        .or_else(|| remote.strip_prefix("git@github.com:"))
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let (owner, repo) = rest.split_once('/')?;
    (!owner.is_empty() && !repo.is_empty() && !repo.contains('/'))
        .then(|| format!("{owner}/{repo}"))
}

/// The hosted link for the receipt of `commit` when the repository at `root`
/// has a GitHub `origin` and the receipt is on its receipts branch (local or
/// fetched).
pub fn published_link(root: &std::path::Path, commit: &str) -> Option<String> {
    let remote = crate::scope::git::git(root, &["remote", "get-url", "origin"]).ok()?;
    let slug = github_slug(remote.trim())?;
    let path = receipt_path_on_branch(commit);
    let published = [RECEIPTS_BRANCH, "origin/qedseal-receipts"]
        .iter()
        .any(|b| matches!(crate::scope::git::show(root, b, &path), Ok(Some(_))));
    published.then(|| viewer_url(&slug, Some(commit)))
}

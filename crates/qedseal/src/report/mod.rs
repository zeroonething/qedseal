//! Reports for other tools and for people: SARIF for code scanning, Markdown
//! and JSON for pull request comments and job summaries.

pub mod fork;
pub mod markdown;
pub mod sarif;

pub use markdown::{ReceiptInfo, ReportSummary, badge_label, badge_url, summary, to_markdown};
pub use sarif::to_sarif;

//! Evidence-weakening detection.
//!
//! Compares the base and head versions of changed TypeScript/JavaScript and
//! Python files
//! and reports changes that make checks easier to pass without making the code
//! more correct: deleted or skipped tests, removed or loosened assertions,
//! removed or changed spec properties, lowered run counts, new type escapes
//! and new lint disables. Parsing is tree-sitter based and error tolerant: a
//! file with syntax errors yields whatever can be recovered.

mod detect;

pub use detect::{compare_file, detect, mutation_score_lowered};

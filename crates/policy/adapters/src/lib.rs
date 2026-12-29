//! Adaptadores da política.

mod sqlite_audit;
mod terminal;

pub use sqlite_audit::{OpenAuditError, SqliteAuditLog};
pub use terminal::{TerminalPrompt, stdin_lines, why};

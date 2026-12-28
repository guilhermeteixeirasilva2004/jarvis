//! Adaptadores da política.

mod sqlite_audit;

pub use sqlite_audit::{OpenAuditError, SqliteAuditLog};

//! Decide se uma ação pode acontecer. Determinístico: nada aqui depende do que
//! o modelo diz sobre a própria ação.

mod approval;
mod audit;
mod paths;
mod policy;
mod programs;
mod rules;

pub use approval::{Answer, ApprovalPrompt, ApprovalRequest, Undo, escape_for_terminal};
pub use audit::{
    AuditError, AuditEvent, AuditEventKind, AuditLog, ChainEntry, DecidedBy, GENESIS_HASH,
};
pub use paths::mentions_secret;
pub use policy::{ActionView, Policy, Verdict};
pub use programs::is_forbidden as is_forbidden_program;
pub use rules::Rules;

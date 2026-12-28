//! Domínio do agente: tipos, portas e, adiante, o laço. Sem E/S.
//!
//! Os formatos estão em `docs/CONTRATOS.md`.

mod action;
mod outcome;
mod ports;
mod record;

pub use action::{Action, Arguments, InvalidReply, ProposedAction};
pub use outcome::{ErrorCode, Execution, Flow, StopReason, ToolError, ToolOutcome, ToolStatus};
pub use ports::{
    CallLimits, CancelToken, Message, ModelError, ModelGateway, ModelOutput, ModelReply,
    ModelRequest, ModelRole, Randomness, SessionStore, StoreError, ToolExecutor, ToolSpec, Usage,
};
pub use record::{StepRecord, StepStatus, TaskRecord};

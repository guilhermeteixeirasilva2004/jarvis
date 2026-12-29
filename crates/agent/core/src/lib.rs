//! Domínio do agente: laço, contexto, limites e portas. Sem E/S.
//!
//! Os formatos estão em `docs/CONTRATOS.md`.

mod action;
mod context;
mod episode;
mod lesson;
mod outcome;
mod ports;
mod record;
mod run;

pub use action::{Action, Arguments, InvalidReply, ProposedAction};
pub use context::{ContextBudget, PROMPT_VERSION};
pub use episode::{Episode, MAX_EPISODES, Signs, guess, similar};
pub use lesson::{lesson_messages, read_lesson};
pub use outcome::{Execution, Flow, StopReason, ToolOutcome, ToolStatus, Work};
pub use ports::{
    CallLimits, CancelToken, Message, ModelError, ModelGateway, ModelOutput, ModelReply,
    ModelRequest, ModelRole, Randomness, SessionStore, StoreError, ToolExecutor, ToolSpec, Usage,
};
pub use record::{PastTask, StepRecord, StepStatus, TaskRecord};
pub use run::{Agent, Limits, Ports, RequestTooLarge, TaskInput, TaskReport, UNTESTED_ANSWER};

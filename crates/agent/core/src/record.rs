//! O que fica salvo de cada tarefa: `docs/DADOS.md`, seção 2.

use std::time::Duration;

use jarvis_kernel::{SessionId, TaskId, Timestamp};

use crate::{Action, ProposedAction, ToolStatus, Usage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRecord {
    pub id: TaskId,
    pub session: SessionId,
    pub request: String,
    pub prompt_version: &'static str,
    pub started_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    /// Uma ação foi proposta e teve este resultado.
    Tool(ToolStatus),
    /// Vai ser executada. Se for isto que ficou salvo, houve uma queda, e não se
    /// sabe se a ação aconteceu.
    Unknown,
    /// Resposta inválida, ou ação que o núcleo não deixou executar.
    Rejected,
    /// Resposta final do modelo.
    Final,
}

impl StepStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tool(status) => status.as_str(),
            Self::Unknown => "unknown",
            Self::Rejected => "error",
            Self::Final => "final",
        }
    }
}

/// Pedido anterior da mesma sessão.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastTask {
    pub request: String,
    /// Só as que chegaram a ter resultado.
    pub actions: Vec<(ProposedAction, ToolStatus)>,
    /// `None` se a tarefa não chegou ao fim.
    pub answer: Option<String>,
}

/// Uma volta do laço: toda chamada ao modelo conta como passo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    pub task: TaskId,
    pub step: u32,
    pub action: Option<Action>,
    pub status: StepStatus,
    pub content: String,
    pub artifact: Option<String>,
    pub usage: Usage,
    pub duration: Duration,
}

//! O que o agente precisa do mundo de fora. As portas são síncronas: há uma
//! tarefa e uma inferência por vez (ADR 021).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jarvis_kernel::{SessionId, TaskId, Timestamp, ToolName};

use crate::{Action, Execution, PastTask, ProposedAction, StepRecord, StopReason, TaskRecord};

/// Pedido de cancelamento, compartilhado entre a interface e quem executa.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Limites que todo adaptador demorado deve respeitar.
#[derive(Debug, Clone, Copy)]
pub struct CallLimits<'a> {
    pub cancel: &'a CancelToken,
    /// Quanto resta do tempo da tarefa.
    pub time_left: Duration,
}

/// O agente pede um papel; a configuração diz qual modelo o cumpre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRole {
    Fast,
    Main,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    System(String),
    User(String),
    /// Resposta final de um pedido anterior.
    Answer(String),
    ToolCall(ProposedAction),
    ToolResult {
        tool: ToolName,
        text: String,
    },
}

/// Ferramenta como o modelo a vê.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: ToolName,
    pub description: String,
    /// JSON Schema dos argumentos.
    pub input_schema: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelRequest<'a> {
    pub role: ModelRole,
    pub messages: &'a [Message],
    pub tools: &'a [ToolSpec],
    pub max_output_tokens: u32,
}

/// O adaptador só separa texto de chamada de ferramenta. Quem valida a chamada
/// é o núcleo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelOutput {
    Text(String),
    ToolCall { json: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelReply {
    pub output: ModelOutput,
    pub usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    /// O adaptador já esgotou as próprias tentativas.
    #[error("model unavailable: {0}")]
    Unavailable(String),
    #[error("cancelled")]
    Cancelled,
}

pub trait ModelGateway {
    fn complete(
        &self,
        request: ModelRequest<'_>,
        limits: CallLimits<'_>,
    ) -> Result<ModelReply, ModelError>;
}

/// Erro de ferramenta, negação e ferramenta desconhecida são resultados, não
/// falhas do laço.
pub trait ToolExecutor {
    fn available(&self) -> Vec<ToolSpec>;
    fn execute(&self, action: &Action, limits: CallLimits<'_>) -> Execution;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("session store failed: {0}")]
pub struct StoreError(pub String);

/// O que foi confirmado com `Ok` sobrevive a uma queda.
pub trait SessionStore {
    /// Pedidos anteriores da sessão, do mais antigo para o mais novo.
    fn load(&self, session: SessionId) -> Result<Vec<PastTask>, StoreError>;
    fn start_task(&self, task: &TaskRecord) -> Result<(), StoreError>;
    /// Chamado antes de uma ação ter efeito, para que uma queda no meio dela
    /// deixe rastro.
    fn begin(&self, step: &StepRecord) -> Result<(), StoreError>;
    /// Salva o passo concluído, no lugar do que `begin` deixou.
    fn append(&self, step: &StepRecord) -> Result<(), StoreError>;
    fn finish_task(
        &self,
        task: TaskId,
        reason: StopReason,
        at: Timestamp,
    ) -> Result<(), StoreError>;
}

/// Bytes aleatórios para os IDs. O domínio não sorteia nada.
pub trait Randomness {
    fn bytes(&self) -> [u8; 10];
}

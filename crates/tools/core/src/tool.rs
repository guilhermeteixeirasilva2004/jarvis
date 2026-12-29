use std::time::Duration;

use jarvis_kernel::{ActionId, Effect, ToolError, ToolName};

use crate::Authorized;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDefinition {
    pub name: ToolName,
    /// Em inglês e curta: é o que o modelo lê.
    pub description: String,
    /// JSON Schema dos argumentos.
    pub input_schema: String,
}

/// Uma ação proposta, com argumentos em JSON canônico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: ActionId,
    pub tool: ToolName,
    pub arguments: String,
    pub arguments_hash: String,
}

/// Texto para o modelo, já dentro do limite de saída.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolOutput {
    pub text: String,
    pub truncated: bool,
    /// Hash da saída completa em disco, quando houve corte.
    pub artifact: Option<String>,
}

/// Um comando pode falhar e ainda assim ter o que mostrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolFailure {
    pub error: ToolError,
    pub output: ToolOutput,
}

impl From<ToolError> for ToolFailure {
    fn from(error: ToolError) -> Self {
        Self {
            error,
            output: ToolOutput::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct RunLimits<'a> {
    pub is_cancelled: &'a dyn Fn() -> bool,
    pub time_left: Duration,
}

pub trait Tool {
    fn definition(&self) -> &ToolDefinition;

    /// Falso se quem a oferece parou de vez: o modelo deixa de vê-la.
    fn is_available(&self) -> bool {
        true
    }

    /// Valida os argumentos e diz tudo que a ação vai tocar. Não tem efeito
    /// nenhum: roda antes da autorização.
    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError>;

    /// Só é alcançável com uma autorização, que só o `ToolService` cria.
    fn run(&self, action: Authorized<'_>, limits: RunLimits<'_>)
    -> Result<ToolOutput, ToolFailure>;
}

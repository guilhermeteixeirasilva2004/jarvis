use std::time::Duration;

use nexus_kernel::{ErrorCode, ToolError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Ok,
    Error,
    Denied,
}

impl ToolStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Denied => "denied",
        }
    }
}

/// Resultado de uma ferramenta. O status sai do erro, então os dois nunca se
/// contradizem.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolOutcome {
    /// Texto que vai ao modelo, já cortado pelo executor.
    pub content: String,
    pub truncated: bool,
    /// Hash da saída completa em disco, quando houve corte.
    pub artifact: Option<String>,
    pub error: Option<ToolError>,
}

impl ToolOutcome {
    #[must_use]
    pub fn status(&self) -> ToolStatus {
        match self.error.as_ref().map(|error| error.code) {
            None => ToolStatus::Ok,
            Some(ErrorCode::DeniedByPolicy | ErrorCode::DeniedByUser) => ToolStatus::Denied,
            Some(_) => ToolStatus::Error,
        }
    }
}

/// O que o laço faz depois de uma ação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// O usuário respondeu "parar" ao pedido de aprovação.
    StoppedByUser,
    /// A auditoria não gravou o resultado: nada mais pode executar.
    Halt,
}

/// O que a ação fez com o código do projeto. Quem sabe é o executor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Work {
    #[default]
    Other,
    /// Mudou código que dá para rodar.
    ChangedCode,
    /// Rodou um programa até o fim, com ou sem erro.
    RanProgram,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Execution {
    pub outcome: ToolOutcome,
    /// Tempo parado em pedido de aprovação; não conta no limite da tarefa.
    pub waited_for_user: Duration,
    pub flow: Flow,
    pub work: Work,
}

/// Motivo de encerramento: `docs/CONTRATOS.md`, seção 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Completed,
    StepLimit,
    TimeLimit,
    NoProgress,
    InvalidOutput,
    ModelUnavailable,
    Denied,
    Cancelled,
    InternalError,
}

impl StopReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::StepLimit => "step_limit",
            Self::TimeLimit => "time_limit",
            Self::NoProgress => "no_progress",
            Self::InvalidOutput => "invalid_output",
            Self::ModelUnavailable => "model_unavailable",
            Self::Denied => "denied",
            Self::Cancelled => "cancelled",
            Self::InternalError => "internal_error",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_follows_the_error() {
        let status = |code| {
            ToolOutcome {
                error: Some(ToolError {
                    code,
                    message: String::new(),
                }),
                ..ToolOutcome::default()
            }
            .status()
        };
        assert_eq!(ToolOutcome::default().status(), ToolStatus::Ok);
        assert_eq!(status(ErrorCode::DeniedByPolicy), ToolStatus::Denied);
        assert_eq!(status(ErrorCode::DeniedByUser), ToolStatus::Denied);
        assert_eq!(status(ErrorCode::CommandFailed), ToolStatus::Error);
        assert_eq!(status(ErrorCode::Unavailable), ToolStatus::Error);
    }
}

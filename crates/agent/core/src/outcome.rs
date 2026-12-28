use std::time::Duration;

/// Código de erro de ferramenta: `docs/CONTRATOS.md`, seção 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    InvalidArguments,
    UnknownTool,
    NotFound,
    MatchNotUnique,
    OutsideWorkspace,
    CommandFailed,
    Timeout,
    TooLarge,
    DeniedByPolicy,
    DeniedByUser,
    Unavailable,
    Internal,
}

impl ErrorCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidArguments => "invalid_arguments",
            Self::UnknownTool => "unknown_tool",
            Self::NotFound => "not_found",
            Self::MatchNotUnique => "match_not_unique",
            Self::OutsideWorkspace => "outside_workspace",
            Self::CommandFailed => "command_failed",
            Self::Timeout => "timeout",
            Self::TooLarge => "too_large",
            Self::DeniedByPolicy => "denied_by_policy",
            Self::DeniedByUser => "denied_by_user",
            Self::Unavailable => "unavailable",
            Self::Internal => "internal",
        }
    }
}

/// `message` vai ao modelo: curta, em inglês, dizendo como corrigir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub code: ErrorCode,
    pub message: String,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Execution {
    pub outcome: ToolOutcome,
    /// Tempo parado em pedido de aprovação; não conta no limite da tarefa.
    pub waited_for_user: Duration,
    pub flow: Flow,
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

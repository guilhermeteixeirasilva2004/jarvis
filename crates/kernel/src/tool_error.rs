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

use std::time::Duration;

use jarvis_kernel::{ActionId, Clock, Effect, ErrorCode, ToolError, ToolName};

use crate::permission::Permission;
use crate::{RunLimits, Tool, ToolCall, ToolDefinition};

/// O que a política precisa saber para decidir.
#[derive(Debug, Clone, Copy)]
pub struct ActionRequest<'a> {
    pub id: ActionId,
    pub tool: &'a ToolName,
    pub arguments: &'a str,
    pub arguments_hash: &'a str,
    pub effects: &'a [Effect],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// A autorização já está gravada na auditoria.
    Allow,
    DeniedByPolicy,
    DeniedByUser,
    /// O usuário mandou parar a tarefa.
    Stop,
    /// A auditoria não gravou: a ação não pode executar.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authorization {
    pub decision: Decision,
    pub waited_for_user: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the audit log could not be written")]
pub struct AuditUnavailable;

/// Autoriza e registra. Desconhecido é negado; falha interna é negada.
pub trait PolicyGuard {
    fn authorize(
        &self,
        request: ActionRequest<'_>,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Authorization;

    fn record_result(
        &self,
        request: ActionRequest<'_>,
        succeeded: bool,
    ) -> Result<(), AuditUnavailable>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    StoppedByUser,
    /// O resultado não pôde ser auditado: nada mais pode executar.
    Halt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolReport {
    pub result: Result<String, ToolError>,
    pub waited_for_user: Duration,
    pub flow: Flow,
}

impl ToolReport {
    fn refused(code: ErrorCode, message: &str) -> Self {
        Self {
            result: Err(ToolError {
                code,
                message: message.to_owned(),
            }),
            waited_for_user: Duration::ZERO,
            flow: Flow::Continue,
        }
    }
}

/// Único lugar que executa ferramentas.
pub struct ToolService<'a> {
    pub tools: Vec<Box<dyn Tool + 'a>>,
    pub guard: &'a dyn PolicyGuard,
    pub clock: &'a dyn Clock,
}

impl ToolService<'_> {
    #[must_use]
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools
            .iter()
            .map(|tool| tool.definition().clone())
            .collect()
    }

    #[must_use]
    pub fn execute(&self, call: &ToolCall, limits: RunLimits<'_>) -> ToolReport {
        let Some(tool) = self
            .tools
            .iter()
            .find(|tool| tool.definition().name == call.tool)
        else {
            return ToolReport::refused(ErrorCode::UnknownTool, "there is no tool with this name");
        };
        let effects = match tool.effects(&call.arguments) {
            Ok(effects) => effects,
            Err(error) => return ToolReport::refused(error.code, &error.message),
        };
        let request = ActionRequest {
            id: call.id,
            tool: &call.tool,
            arguments: &call.arguments,
            arguments_hash: &call.arguments_hash,
            effects: &effects,
        };
        let authorization = self.guard.authorize(request, limits.is_cancelled);
        let mut report = match authorization.decision {
            Decision::Allow => self.run_authorized(tool.as_ref(), call, request, limits),
            decision => refusal(decision),
        };
        report.waited_for_user = authorization.waited_for_user;
        report
    }

    fn run_authorized(
        &self,
        tool: &dyn Tool,
        call: &ToolCall,
        request: ActionRequest<'_>,
        limits: RunLimits<'_>,
    ) -> ToolReport {
        let permission = Permission::issue(call, self.clock.monotonic());
        let result = match permission.redeem(call, self.clock.monotonic()) {
            Some(action) => tool.run(action, limits),
            None => Err(ToolError {
                code: ErrorCode::Unavailable,
                message: "the permission expired; ask again".to_owned(),
            }),
        };
        let recorded = self.guard.record_result(request, result.is_ok());
        ToolReport {
            result,
            waited_for_user: Duration::ZERO,
            flow: if recorded.is_ok() {
                Flow::Continue
            } else {
                Flow::Halt
            },
        }
    }
}

fn refusal(decision: Decision) -> ToolReport {
    let (code, message) = match decision {
        Decision::DeniedByUser | Decision::Stop => {
            (ErrorCode::DeniedByUser, "the user refused this action")
        }
        Decision::Unavailable => (ErrorCode::Unavailable, "the audit log is not available"),
        Decision::DeniedByPolicy | Decision::Allow => {
            (ErrorCode::DeniedByPolicy, "this action is not allowed")
        }
    };
    ToolReport {
        flow: match decision {
            Decision::Stop => Flow::StoppedByUser,
            Decision::Unavailable => Flow::Halt,
            _ => Flow::Continue,
        },
        ..ToolReport::refused(code, message)
    }
}

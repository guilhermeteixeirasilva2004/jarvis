//! Ligam os módulos, que não se conhecem: agente → ferramentas → política.

use jarvis_agent_core::{Action, CallLimits, Execution, Flow, ToolExecutor, ToolOutcome, ToolSpec};
use jarvis_policy_core::{ActionView, Policy, Verdict};
use jarvis_tools_core::{
    ActionRequest, AuditUnavailable, Authorization, Decision, PolicyGuard, RunLimits, ToolCall,
    ToolService,
};

pub struct PolicyBridge<'a>(pub Policy<'a>);

const fn view(request: ActionRequest<'_>) -> ActionView<'_> {
    ActionView {
        id: request.id,
        tool: request.tool,
        arguments: request.arguments,
        arguments_hash: request.arguments_hash,
        effects: request.effects,
    }
}

impl PolicyGuard for PolicyBridge<'_> {
    fn authorize(
        &self,
        request: ActionRequest<'_>,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Authorization {
        let (verdict, waited_for_user) = self.0.authorize(view(request), is_cancelled);
        Authorization {
            decision: match verdict {
                Verdict::Allowed => Decision::Allow,
                Verdict::DeniedByPolicy => Decision::DeniedByPolicy,
                Verdict::DeniedByUser => Decision::DeniedByUser,
                Verdict::Stopped => Decision::Stop,
                Verdict::Unavailable => Decision::Unavailable,
            },
            waited_for_user,
        }
    }

    fn record_result(
        &self,
        request: ActionRequest<'_>,
        succeeded: bool,
    ) -> Result<(), AuditUnavailable> {
        self.0
            .record_result(view(request), succeeded)
            .map_err(|_| AuditUnavailable)
    }
}

/// As ferramentas como o laço do agente as vê.
pub struct GuardedTools<'a>(pub ToolService<'a>);

impl ToolExecutor for GuardedTools<'_> {
    fn available(&self) -> Vec<ToolSpec> {
        self.0
            .definitions()
            .into_iter()
            .map(|tool| ToolSpec {
                name: tool.name,
                description: tool.description,
                input_schema: tool.input_schema,
            })
            .collect()
    }

    fn execute(&self, action: &Action, limits: CallLimits<'_>) -> Execution {
        let arguments = &action.proposal.arguments;
        let call = ToolCall {
            id: action.id,
            tool: action.proposal.tool.clone(),
            arguments: arguments.as_json().to_owned(),
            arguments_hash: arguments.hash().to_owned(),
        };
        let limits = RunLimits {
            is_cancelled: &|| limits.cancel.is_cancelled(),
            time_left: limits.time_left,
        };
        let report = self.0.execute(&call, limits);
        let (output, error) = match report.result {
            Ok(output) => (output, None),
            Err(failure) => (failure.output, Some(failure.error)),
        };
        Execution {
            outcome: ToolOutcome {
                content: output.text,
                truncated: output.truncated,
                artifact: output.artifact,
                error,
            },
            waited_for_user: report.waited_for_user,
            flow: match report.flow {
                jarvis_tools_core::Flow::Continue => Flow::Continue,
                jarvis_tools_core::Flow::StoppedByUser => Flow::StoppedByUser,
                jarvis_tools_core::Flow::Halt => Flow::Halt,
            },
        }
    }
}

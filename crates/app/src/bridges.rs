//! Ligam os módulos, que não se conhecem: agente → ferramentas → política.

use std::path::{Path, PathBuf};

use nexus_agent_core::{
    Action, CallLimits, Execution, Flow, ToolExecutor, ToolOutcome, ToolSpec, Work,
};
use nexus_kernel::ErrorCode;
use nexus_policy_core::{ActionView, Policy, Verdict};
use nexus_tools_core::{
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

/// Extensões que `run_command` consegue compilar ou rodar.
const RUNNABLE: [&str; 6] = ["rs", "go", "py", "js", "mjs", "cjs"];

/// O comando de teste deu certo só porque não havia nenhum teste? O 9B tomava o
/// `ok` do `cargo test` como prova.
fn ran_zero_tests(output: &str) -> bool {
    let counts: Vec<bool> = output.lines().filter_map(ran_tests).collect();
    !counts.is_empty() && counts.iter().all(|ran| !ran)
}

/// `None` se a linha não diz quantos testes rodaram.
fn ran_tests(line: &str) -> Option<bool> {
    if line.ends_with("[no test files]") {
        return Some(false);
    }
    // O Go não conta os testes, só diz que o pacote passou.
    if line.starts_with("ok  \t") {
        return Some(true);
    }
    // Rust, Python e Node, nesta ordem.
    ["running ", "Ran ", "# tests ", "ℹ tests "]
        .iter()
        .find_map(|start| line.strip_prefix(start))
        .and_then(|rest| rest.split(' ').next()?.parse::<u32>().ok())
        .map(|count| count > 0)
}

impl GuardedTools<'_> {
    fn work(&self, call: &ToolCall, error: Option<ErrorCode>, output: &str) -> Work {
        match (call.tool.as_str(), error) {
            ("run_command", None) if ran_zero_tests(output) => Work::Other,
            // Um teste que falhou também mostrou o que o código faz.
            ("run_command", None | Some(ErrorCode::CommandFailed | ErrorCode::Timeout)) => {
                Work::RanProgram
            }
            ("write_file" | "edit_file", None) if self.can_run(&call.arguments) => {
                Work::ChangedCode
            }
            _ => Work::Other,
        }
    }

    fn can_run(&self, arguments: &str) -> bool {
        let path = serde_json::from_str::<serde_json::Value>(arguments)
            .ok()
            .and_then(|all| all.get("path")?.as_str().map(PathBuf::from));
        let is_code = path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|extension| RUNNABLE.iter().any(|known| extension == *known));
        // Sem sandbox não há `run_command`, e cobrar um teste não adiantaria.
        is_code
            && self
                .0
                .definitions()
                .iter()
                .any(|tool| tool.name.as_str() == "run_command")
    }
}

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
        let work = self.work(&call, error.as_ref().map(|error| error.code), &output.text);
        Execution {
            outcome: ToolOutcome {
                content: output.text,
                truncated: output.truncated,
                artifact: output.artifact,
                error,
            },
            waited_for_user: report.waited_for_user,
            flow: match report.flow {
                nexus_tools_core::Flow::Continue => Flow::Continue,
                nexus_tools_core::Flow::StoppedByUser => Flow::StoppedByUser,
                nexus_tools_core::Flow::Halt => Flow::Halt,
            },
            work,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ran_zero_tests;

    #[test]
    fn a_run_without_tests_proves_nothing() {
        for nothing in [
            "running 0 tests\n\ntest result: ok.\n\nrunning 0 tests\n",
            "?   \tp\t[no test files]\n",
            "Ran 0 tests in 0.000s\n",
            "# tests 0\n# pass 0\n",
        ] {
            assert!(ran_zero_tests(nothing), "{nothing}");
        }
        for something in [
            "running 0 tests\n\nrunning 1 test\n",
            "?   \ta\t[no test files]\nok  \tb\t0.01s\n",
            "Ran 2 tests in 0.000s\n",
            "# tests 1\n",
            // Rodou o programa: não diz nada sobre testes.
            "14\n",
            "",
            "running late\n",
        ] {
            assert!(!ran_zero_tests(something), "{something}");
        }
    }
}

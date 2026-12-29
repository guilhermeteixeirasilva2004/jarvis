use std::path::Path;
use std::rc::Rc;

use nexus_kernel::{Effect, ErrorCode, ToolError, ToolNameError};
use nexus_tools_core::{
    Authorized, CommandBudget, MemoryGauge, MemoryRules, RunLimits, Tool, ToolDefinition,
    ToolFailure, ToolOutput,
};
use serde::Deserialize;

use crate::history::Before;
use crate::sandbox::{End, Launch};
use crate::workspace::refuse;
use crate::{Artifacts, History, Sandbox, Workspace};

/// Os únicos comandos com rede. Só baixam dependências; compilar vem depois,
/// sem rede.
const DOWNLOADS: &[(&str, &[&str])] = &[
    ("cargo", &["fetch"]),
    ("cargo", &["fetch", "--locked"]),
    ("go", &["mod", "download"]),
];

pub struct Commands {
    /// O que a política permite, para o modelo não perder passos tentando outros.
    /// Quem decide continua sendo ela.
    pub programs: Vec<String>,
    pub sandbox: Rc<Sandbox>,
    pub artifacts: Artifacts,
    pub max_output_bytes: usize,
    pub history: Rc<History>,
    /// Lida antes de cada comando.
    pub memory: Box<dyn MemoryGauge>,
    /// RAM que os comandos deixam para o resto da máquina.
    pub reserve_mb: u32,
    /// O comando precisa de rede ou de algo fora do projeto? O sandbox não dá
    /// nenhum dos dois, então nem vale a pena perguntar ao usuário.
    pub needs_more: Box<dyn Fn(&Effect) -> bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandArguments {
    program: String,
    args: Vec<String>,
}

struct RunCommand<'a> {
    commands: &'a Commands,
    workspace: &'a Workspace,
    definition: ToolDefinition,
}

impl Commands {
    pub fn tool<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> Result<Box<dyn Tool + 'a>, ToolNameError> {
        Ok(Box::new(RunCommand {
            commands: self,
            workspace,
            definition: ToolDefinition {
                name: "run_command".parse()?,
                description: format!(
                    "Run a program in the project directory, without a shell and without \
                     network. The only programs are: {}.",
                    self.programs.join(", ")
                ),
                input_schema: schema(&self.programs),
            },
        }))
    }
}

/// Os campos ficam nesta ordem porque é nela que o modelo os escreve.
fn schema(programs: &[String]) -> String {
    let programs = serde_json::json!(programs);
    format!(
        r#"{{"type":"object","properties":{{"program":{{"enum":{programs}}},"args":{{"type":"array","items":{{"type":"string"}}}}}},"required":["program","args"],"additionalProperties":false}}"#
    )
}

fn is_download(program: &str, args: &[String]) -> bool {
    DOWNLOADS
        .iter()
        .any(|(name, expected)| *name == program && args == *expected)
}

/// Um formatador muda os testes sem mudar o que eles conferem.
fn is_formatter(program: &str, args: &[String]) -> bool {
    matches!(program, "cargo" | "go") && args.first().is_some_and(|name| name == "fmt")
}

impl Tool for RunCommand<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let CommandArguments { program, args } = serde_json::from_str(arguments)
            .map_err(|error| refuse(ErrorCode::InvalidArguments, error.to_string()))?;
        if program.contains('\0') || args.iter().any(|arg| arg.contains('\0')) {
            return Err(refuse(ErrorCode::InvalidArguments, "invalid character"));
        }
        let download = is_download(&program, &args);
        let effect = Effect::RunProgram { program, args };
        if !download && (self.commands.needs_more)(&effect) {
            if matches!(&effect, Effect::RunProgram { program, .. } if program == "git") {
                return Err(refuse(
                    ErrorCode::Unavailable,
                    crate::git::instead_of_command(self.workspace),
                ));
            }
            return Err(refuse(
                ErrorCode::Unavailable,
                "commands cannot use the network or leave the workspace; to download dependencies use exactly: cargo fetch, or go mod download",
            ));
        }
        let mut effects = vec![effect];
        let protected = self.workspace.protected()?;
        if !self.commands.history.can_copy(self.workspace, &protected) {
            effects.push(Effect::WithoutCopy);
        }
        Ok(effects)
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let [Effect::RunProgram { program, args }, rest @ ..] = action.effects() else {
            return Err(refuse(ErrorCode::Internal, "unexpected effects").into());
        };
        let rules = MemoryRules {
            max_mb: self.commands.sandbox.settings().memory_mb,
            reserve_mb: self.commands.reserve_mb,
        };
        let budget = rules.budget(self.commands.memory.as_ref())?;
        let protected = self.workspace.protected()?;
        // Sem cópia, só se o usuário aceitou rodar assim.
        let before = if rest.contains(&Effect::WithoutCopy) {
            None
        } else {
            let title = format!("{program} {}", args.join(" "));
            let history = &self.commands.history;
            let before = history.before(action.id(), title, self.workspace, &protected);
            Some(before.map_err(|error| {
                tracing::error!(%error, "the project was not copied");
                refuse(
                    ErrorCode::Unavailable,
                    "the project could not be copied first, so nothing ran; \
                     if you call it again, the user will be asked",
                )
            })?)
        };
        let launch = Launch {
            root: Path::new(self.workspace.root()),
            protected: &protected,
            program,
            args,
            downloads: is_download(program, args),
            read_only: false,
            extra: &[],
            budget,
            git: None,
        };
        let finished = self
            .commands
            .sandbox
            .run(launch, limits.time_left, limits.is_cancelled)
            .map_err(|error| {
                tracing::error!(%error, "sandbox failed");
                refuse(ErrorCode::Unavailable, "the sandbox failed")
            })?;
        let disarmed = self.workspace.disarm_new_git(&protected)?;

        let mut output = present(
            &finished.output,
            &self.commands.artifacts,
            self.commands.max_output_bytes,
        );
        for name in disarmed {
            let note = format!(
                "[a new git repository is not allowed; part of it was renamed to {name}]\n"
            );
            output.text.push_str(&note);
        }
        if let Some(before) = before {
            output
                .text
                .push_str(&self.summary(before, is_formatter(program, args))?);
        }
        match self.commands.failure(finished.end, limits, budget) {
            None => Ok(output),
            Some(error) => Err(ToolFailure { error, output }),
        }
    }
}

impl RunCommand<'_> {
    /// Uma falha aqui não perde a cópia: ela continua inteira no histórico.
    fn summary(&self, before: Before, may_change_tests: bool) -> Result<String, ToolError> {
        let now = self.workspace.protected()?;
        let history = &self.commands.history;
        Ok(
            match history.after(before, self.workspace, &now, may_change_tests) {
                Ok(summary) => summary.to_string(),
                Err(error) => {
                    tracing::warn!(%error, "the changes were not listed");
                    String::new()
                }
            },
        )
    }
}

impl Commands {
    fn failure(&self, end: End, limits: RunLimits<'_>, budget: CommandBudget) -> Option<ToolError> {
        let settings = self.sandbox.settings();
        let (code, message) = match end {
            End::Exited(Some(0)) => return None,
            // 137 é morto pelo sistema, visto de dentro do sandbox.
            End::Exited(None | Some(137)) => (
                ErrorCode::CommandFailed,
                format!(
                    "the program was killed; the limit is {} MB of memory",
                    budget.memory_mb
                ),
            ),
            End::Exited(Some(status)) => (
                ErrorCode::CommandFailed,
                format!("the program ended with exit code {status}"),
            ),
            End::TimedOut => (
                ErrorCode::Timeout,
                format!(
                    "stopped after {} seconds",
                    settings.timeout.min(limits.time_left).as_secs()
                ),
            ),
            End::Cancelled => (ErrorCode::Unavailable, "cancelled".to_owned()),
            End::TooMuchOutput => (
                ErrorCode::TooLarge,
                "stopped because it wrote too much output".to_owned(),
            ),
        };
        Some(refuse(code, message))
    }
}

/// Começo e fim da saída. O texto completo vai para o disco.
pub(crate) fn present(bytes: &[u8], artifacts: &Artifacts, max_bytes: usize) -> ToolOutput {
    let text = String::from_utf8_lossy(bytes);
    if text.trim().is_empty() {
        return ToolOutput {
            text: "the program wrote nothing\n".to_owned(),
            ..ToolOutput::default()
        };
    }
    let Some(text) = shorten(&text, max_bytes) else {
        return ToolOutput {
            text: text.into_owned(),
            ..ToolOutput::default()
        };
    };
    let artifact = artifacts
        .save(bytes)
        .inspect_err(|error| tracing::warn!(%error, "full output was not saved"))
        .ok();
    ToolOutput {
        text,
        truncated: true,
        artifact,
    }
}

/// Um terço do começo e dois do fim, onde ficam os erros. `None` se já cabe.
fn shorten(text: &str, max_bytes: usize) -> Option<String> {
    if text.len() <= max_bytes {
        return None;
    }
    let (head, rest) = text.split_at(text.floor_char_boundary(max_bytes / 3));
    let tail_start = rest.ceil_char_boundary(rest.len().saturating_sub(max_bytes / 3 * 2));
    let (middle, tail) = rest.split_at(tail_start);
    // Prefere cortar em fim de linha.
    let (head, extra) = head
        .rfind('\n')
        .map_or((head, ""), |end| head.split_at(end + 1));
    let (more, tail) = tail
        .find('\n')
        .filter(|end| end + 1 < tail.len())
        .map_or(("", tail), |end| tail.split_at(end + 1));
    let omitted = [extra, middle, more]
        .iter()
        .map(|part| part.matches('\n').count())
        .sum::<usize>()
        .max(1);
    let break_line = if head.is_empty() || head.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    Some(format!(
        "{head}{break_line}[... {omitted} lines omitted ...]\n{tail}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_output_keeps_the_start_and_the_end() {
        let text: String = (1..=100).map(|n| format!("linha {n}\n")).collect();
        assert_eq!(shorten(&text, 2_000), None);
        assert_eq!(
            shorten(&text, 60).unwrap(),
            "linha 1\nlinha 2\n[... 94 lines omitted ...]\nlinha 97\nlinha 98\nlinha 99\nlinha 100\n"
        );
        let one_line = "é".repeat(100);
        let cut = shorten(&one_line, 30).unwrap();
        assert_eq!(
            cut,
            format!(
                "{}\n[... 1 lines omitted ...]\n{}",
                "é".repeat(5),
                "é".repeat(10)
            )
        );
    }

    #[test]
    fn only_exact_commands_get_the_network() {
        let check = |program: &str, args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            is_download(program, &args)
        };
        assert!(check("cargo", &["fetch"]));
        assert!(check("go", &["mod", "download"]));
        assert!(!check("cargo", &["fetch", "--config", "x"]));
        assert!(!check("cargo", &["build"]));
        assert!(!check("cargo", &[]));
        assert!(!check("go", &["fetch"]));
    }
}

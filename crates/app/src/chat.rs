//! `jarvisd conversar`: pedidos digitados no terminal, no projeto da pasta atual.

use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use jarvis_agent_adapters::{SessionError, SqliteSessionStore, SystemRandom};
use jarvis_agent_core::{
    Agent, CancelToken, ModelGateway, PastTask, Ports, Randomness, SessionStore, StepRecord,
    StepStatus, StopReason, StoreError, TaskRecord, ToolStatus,
};
use jarvis_kernel::{Clock, SessionId, TaskId, Timestamp, ToolNameError};
use jarvis_memory_adapters::SqliteMemoryStore;
use jarvis_memory_core::MemoryError;
use jarvis_policy_adapters::{SqliteAuditLog, TerminalPrompt};
use jarvis_policy_core::{Policy, escape_for_terminal};
use jarvis_tools_core::ToolService;

use crate::config::Config;
use crate::paths::Paths;
use crate::project::Project;
use crate::{Conversation, GuardedTools, PolicyBridge, Remember};

/// Linhas coladas chegam juntas; esta pausa separa um pedido do próximo.
const PASTE_GAP: Duration = Duration::from_millis(60);
const MAX_ARGUMENTS: usize = 300;
const MAX_ERROR: usize = 600;

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error("não consegui abrir a pasta como projeto: {0}")]
    Project(io::Error),
    #[error("falha no terminal: {0}")]
    Terminal(#[from] io::Error),
    #[error(transparent)]
    Sessions(#[from] SessionError),
    #[error("falha no banco de notas: {0}")]
    Memory(#[from] MemoryError),
    #[error(transparent)]
    Tool(#[from] ToolNameError),
    #[error("caminho com caracteres que não são UTF-8")]
    Path,
}

/// O que já foi aberto e conferido na partida.
pub struct Chat<'a> {
    pub paths: &'a Paths,
    pub config: &'a Config,
    pub clock: &'a dyn Clock,
    pub audit: &'a SqliteAuditLog,
    pub store: &'a SqliteSessionStore,
    pub model: &'a dyn ModelGateway,
}

impl Chat<'_> {
    /// Uma sessão nova, até o usuário sair.
    pub fn run(&self, directory: &Path, lines: &Receiver<String>) -> Result<(), ChatError> {
        let project =
            Project::open(directory, self.paths, self.config).map_err(ChatError::Project)?;
        let workspace = project.rules.workspace.clone();
        let mut screen = io::stdout();
        writeln!(screen, "Projeto: {}", escape_for_terminal(&workspace))?;
        if let Err(error) = &project.commands {
            writeln!(screen, "Sem sandbox, nenhum programa vai rodar: {error}")?;
        }
        writeln!(screen, "Digite um pedido, ou \"sair\".")?;

        let memory = SqliteMemoryStore::open(&self.paths.database)?;
        let prompt = TerminalPrompt::new(
            lines,
            Box::new(io::stdout()),
            self.clock,
            self.config.policy.approval_timeout,
        );
        let guard = PolicyBridge(Policy::new(
            project.rules.clone(),
            &prompt,
            self.audit,
            self.clock,
        ));
        let mut tools = project.tools()?;
        tools.push(Box::new(Remember::new(
            &memory,
            self.clock,
            workspace.clone(),
        )?));
        let tools = GuardedTools(ToolService {
            tools,
            guard: &guard,
            clock: self.clock,
        });
        let random = SystemRandom::open()?;
        let session = SessionId::from_parts(self.clock.now(), random.bytes());
        self.store
            .create_session(session, &workspace, self.clock.now())?;
        let conversation = Conversation {
            agent: Agent {
                ports: Ports {
                    model: self.model,
                    tools: &tools,
                    store: &ShowSteps(self.store),
                    clock: self.clock,
                    random: &random,
                },
                limits: self.config.limits,
                budget: self.config.budget,
            },
            session,
            memory: &memory,
            project: workspace,
        };
        converse(&conversation, lines, &mut screen)?;
        Ok(())
    }
}

/// Lê pedidos até `sair` ou o fim da entrada.
pub fn converse(
    conversation: &Conversation<'_>,
    lines: &Receiver<String>,
    screen: &mut dyn Write,
) -> io::Result<()> {
    loop {
        write!(screen, "\nvocê> ")?;
        screen.flush()?;
        let Ok(mut request) = lines.recv() else {
            return writeln!(screen);
        };
        while let Ok(line) = lines.recv_timeout(PASTE_GAP) {
            request.push('\n');
            request.push_str(&line);
        }
        let request = request.trim();
        match request {
            "" => continue,
            "sair" => return Ok(()),
            _ => {}
        }
        let text = match conversation.ask(request, &CancelToken::default()) {
            Ok(report) => match report.answer {
                Some(answer) => safe_lines(&answer),
                None => format!("[parou: {}]", explain(report.reason)),
            },
            Err(error) => format!("[pedido grande demais: {error}]"),
        };
        writeln!(screen, "\njarvis> {text}")?;
    }
}

/// O texto vem do modelo ou de um arquivo: só a quebra de linha passa.
fn safe_lines(text: &str) -> String {
    text.lines()
        .map(|line| escape_for_terminal(&line.replace('\t', "    ")))
        .collect::<Vec<_>>()
        .join("\n")
}

fn shorten(text: &str, limit: usize) -> String {
    let mut short: String = text.chars().take(limit).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}

const fn explain(reason: StopReason) -> &'static str {
    match reason {
        StopReason::Completed => "concluído",
        StopReason::StepLimit => "limite de passos",
        StopReason::TimeLimit => "limite de tempo",
        StopReason::NoProgress => "sem progresso, repetindo a mesma ação",
        StopReason::InvalidOutput => "o modelo só deu respostas inválidas",
        StopReason::ModelUnavailable => "modelo indisponível; confira o `just modelo`",
        StopReason::Denied => "interrompido por você",
        StopReason::Cancelled => "cancelado",
        StopReason::InternalError => "erro interno; veja os logs e reinicie",
    }
}

/// Mostra cada passo na hora, além de salvar.
struct ShowSteps<'a>(&'a SqliteSessionStore);

/// A ação, antes de executar.
fn started(step: &StepRecord) -> String {
    step.action.as_ref().map_or_else(String::new, |action| {
        let arguments = shorten(action.proposal.arguments.as_json(), MAX_ARGUMENTS);
        format!(
            "  {}. {} {}",
            step.step,
            action.proposal.tool,
            escape_for_terminal(&arguments)
        )
    })
}

/// O resultado. Resposta final não aparece aqui, e sim depois de `jarvis>`.
fn finished(step: &StepRecord) -> Option<String> {
    let result = match step.status {
        StepStatus::Final | StepStatus::Unknown => return None,
        StepStatus::Tool(ToolStatus::Ok) => {
            return Some(format!("     ok, {:.1}s", step.duration.as_secs_f64()));
        }
        StepStatus::Tool(ToolStatus::Denied) => "recusada",
        StepStatus::Tool(ToolStatus::Error) => "erro",
        StepStatus::Rejected => "não executada",
    };
    let detail = safe_lines(&shorten(&step.content, MAX_ERROR)).replace('\n', "\n     ");
    Some(format!("     {result}: {detail}"))
}

fn show(text: &str) {
    // Uma tela fechada não pode derrubar a tarefa no meio.
    let _ = writeln!(io::stdout(), "{text}");
}

impl SessionStore for ShowSteps<'_> {
    fn load(&self, session: SessionId) -> Result<Vec<PastTask>, StoreError> {
        self.0.load(session)
    }

    fn start_task(&self, task: &TaskRecord) -> Result<(), StoreError> {
        self.0.start_task(task)
    }

    fn begin(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.0.begin(step)?;
        show(&started(step));
        Ok(())
    }

    fn append(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.0.append(step)?;
        if let Some(text) = finished(step) {
            show(&text);
        }
        Ok(())
    }

    fn finish_task(
        &self,
        task: TaskId,
        reason: StopReason,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        self.0.finish_task(task, reason, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_agent_core::{Action, ProposedAction, Usage};
    use jarvis_kernel::ActionId;

    #[test]
    fn steps_are_shown_short_and_without_control_characters() {
        let at = Timestamp::from_millis(1);
        let task = TaskId::from_parts(at, [1; 10]);
        let json = format!(
            r#"{{"tool":"read_file","arguments":{{"path":"{}\u202e"}}}}"#,
            "x".repeat(250)
        );
        let mut step = StepRecord {
            task,
            step: 2,
            action: Some(Action {
                id: ActionId::from_parts(at, [1; 10]),
                task,
                step: 2,
                proposal: ProposedAction::parse(&json).unwrap(),
            }),
            status: StepStatus::Tool(ToolStatus::Error),
            content: format!("a\n\u{1b}[2J{}", "y".repeat(900)),
            artifact: None,
            usage: Usage::default(),
            duration: Duration::from_millis(1_500),
        };
        assert!(started(&step).starts_with("  2. read_file {\"path\":\"xxx"));
        assert!(!started(&step).contains('\u{202e}'));
        let error = finished(&step).unwrap();
        assert!(error.starts_with("     erro: a\n     \\u{1b}[2Jyyy") && error.ends_with('…'));
        step.status = StepStatus::Tool(ToolStatus::Ok);
        assert_eq!(finished(&step).unwrap(), "     ok, 1.5s");
        step.status = StepStatus::Final;
        assert_eq!(finished(&step), None);
    }
}

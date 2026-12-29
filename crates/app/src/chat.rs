//! `nexusd conversar`: pedidos digitados no terminal, no projeto da pasta atual.

use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use nexus_agent_adapters::{Live, SessionError, SqliteSessionStore, SystemRandom};
use nexus_agent_core::{
    Agent, ModelGateway, PastTask, Ports, Randomness, SessionStore, StepRecord, StepStatus,
    StopReason, StoreError, TaskRecord, ToolStatus,
};
use nexus_kernel::{Clock, SessionId, TaskId, Timestamp, ToolNameError};
use nexus_memory_adapters::SqliteMemoryStore;
use nexus_memory_core::MemoryError;
use nexus_policy_adapters::{SqliteAuditLog, TerminalPrompt};
use nexus_policy_core::{ApprovalPrompt, Policy, escape_for_terminal};
use nexus_tools_adapters::{History, Summary};
use nexus_tools_core::ToolService;

use crate::config::Config;
use crate::environment;
use crate::episodes;
use crate::paths::Paths;
use crate::project::Project;
use crate::screen::visible;
use crate::undo::changed;
use crate::{Conversation, GuardedTools, Interrupts, PolicyBridge, Remember, Screen, View};

/// Linhas coladas chegam juntas; esta pausa separa um pedido do próximo.
const PASTE_GAP: Duration = Duration::from_millis(60);
/// De quanto em quanto tempo a espera por um pedido confere o Ctrl+C.
const POLL: Duration = Duration::from_millis(50);
const MAX_ERROR: usize = 600;

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error("essa conversa não existe mais neste projeto")]
    NoSession,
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
    pub view: &'a dyn View,
}

impl Chat<'_> {
    /// Conversa no terminal, até o usuário sair.
    pub fn run(
        &self,
        directory: &Path,
        lines: &Receiver<String>,
        screen: &Screen,
        interrupts: &Interrupts,
    ) -> Result<(), ChatError> {
        let prompt = TerminalPrompt::new(
            lines,
            Box::new(io::stdout()),
            self.clock,
            self.config.policy.approval_timeout,
        );
        self.open(directory, None, &prompt, |project, conversation| {
            screen.line(&format!(
                "Projeto: {}",
                escape_for_terminal(&conversation.project)
            ));
            if let Err(error) = &project.commands {
                screen.line(&format!("Sem sandbox, nenhum programa vai rodar: {error}"));
            }
            for notice in &project.servers.notices {
                screen.line(&escape_for_terminal(notice));
            }
            screen.line("Digite um pedido, ou \"sair\". Ctrl+C cancela a tarefa.");
            converse(conversation, lines, screen, interrupts)
        })??;
        Ok(())
    }

    /// Abre o projeto em uma sessão nova, ou na que for pedida, que dura enquanto
    /// `talk` durar.
    pub fn open<T>(
        &self,
        directory: &Path,
        resumed: Option<SessionId>,
        prompt: &dyn ApprovalPrompt,
        talk: impl FnOnce(&Project, &Conversation<'_>) -> T,
    ) -> Result<T, ChatError> {
        let project =
            Project::open(directory, self.paths, self.config).map_err(ChatError::Project)?;
        let workspace = project.rules.workspace.clone();
        let memory = SqliteMemoryStore::open(&self.paths.database)?;
        let guard = PolicyBridge(Policy::new(
            project.rules.clone(),
            prompt,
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
        let session = match resumed {
            Some(session) if self.store.belongs_to(session, &workspace)? => session,
            Some(_) => return Err(ChatError::NoSession),
            None => {
                let session = SessionId::from_parts(self.clock.now(), random.bytes());
                self.store
                    .create_session(session, &workspace, self.clock.now())?;
                session
            }
        };
        let conversation = Conversation {
            agent: Agent {
                ports: Ports {
                    model: self.model,
                    tools: &tools,
                    store: &ShowSteps(self.store, self.view, &project.files.history),
                    clock: self.clock,
                    random: &random,
                },
                limits: self.config.limits,
                budget: self.config.budget,
            },
            session,
            facts: &|| environment::facts(self.config, &self.paths.models),
            overview: &|| project.files.overview(),
            past_tasks: &|request| {
                if self.config.past_tasks {
                    episodes::past_tasks(self.store, &workspace, session, request)
                } else {
                    String::new()
                }
            },
            memory: &memory,
            project: workspace.clone(),
        };
        Ok(talk(&project, &conversation))
    }
}

/// Lê pedidos até `sair`, o fim da entrada ou um Ctrl+C sem tarefa.
pub fn converse(
    conversation: &Conversation<'_>,
    lines: &Receiver<String>,
    screen: &Screen,
    interrupts: &Interrupts,
) -> io::Result<()> {
    while !interrupts.is_leaving() {
        screen.ask()?;
        let Some(mut request) = next_line(lines, interrupts) else {
            screen.line("");
            return Ok(());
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
        let task = interrupts.begin_task();
        let result = conversation.ask(request, &task);
        interrupts.end_task();
        if task.is_cancelled() {
            // O que foi digitado antes de cancelar não vira o próximo pedido.
            while lines.try_recv().is_ok() {}
        }
        match result {
            Ok(report) => match report.answer {
                Some(answer) => {
                    screen.finish(&answer);
                    if report.untested {
                        screen.line("O código mudou e nada rodou depois. Confira antes de usar.");
                    }
                }
                None => screen.stop(&format!("parou: {}", explain(report.reason))),
            },
            Err(error) => screen.stop(&format!("pedido grande demais: {error}")),
        }
    }
    Ok(())
}

/// `None` se é hora de sair.
fn next_line(lines: &Receiver<String>, interrupts: &Interrupts) -> Option<String> {
    while !interrupts.is_leaving() {
        match lines.recv_timeout(POLL) {
            Ok(line) => return Some(line),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    None
}

fn shorten(text: &str, limit: usize) -> String {
    let mut short: String = text.chars().take(limit).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}

pub(crate) const fn explain(reason: StopReason) -> &'static str {
    match reason {
        StopReason::Completed => "concluído",
        StopReason::StepLimit => "limite de passos",
        StopReason::TimeLimit => "limite de tempo",
        StopReason::NoProgress => "sem progresso, repetindo a mesma ação",
        StopReason::InvalidOutput => "o modelo só deu respostas inválidas",
        StopReason::ModelUnavailable => {
            "o modelo não respondeu; se estava descansando, pode ter faltado memória na \
             placa para voltar. Feche o que usa a placa de vídeo e rode `just modelo`"
        }
        StopReason::Denied => "interrompido por você",
        StopReason::Cancelled => "cancelado por você",
        StopReason::InternalError => "erro interno; veja os logs e reinicie",
    }
}

/// Mostra cada passo na hora, além de salvar.
struct ShowSteps<'a>(&'a SqliteSessionStore, &'a dyn View, &'a History);

/// O resultado. Resposta final não aparece aqui, e sim depois de `nexus>`.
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
    let detail = visible(shorten(&step.content, MAX_ERROR).trim_end(), "     ");
    Some(format!("     {result}: {detail}"))
}

impl View for Screen {
    fn live(&self, event: &Live) {
        Self::live(self, event);
    }

    fn step(&self, step: &StepRecord) {
        if let Some(text) = finished(step) {
            self.line(&text);
        }
    }

    fn changed(&self, summary: &Summary) {
        if let Some(text) = changed(summary) {
            self.line(&text);
        }
    }
}

impl SessionStore for ShowSteps<'_> {
    fn load(&self, session: SessionId) -> Result<Vec<PastTask>, StoreError> {
        self.0.load(session)
    }

    fn start_task(&self, task: &TaskRecord) -> Result<(), StoreError> {
        self.0.start_task(task)
    }

    fn begin(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.0.begin(step)
    }

    fn append(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.0.append(step)?;
        self.1.step(step);
        if let Some(summary) = self.2.take_last() {
            self.1.changed(&summary);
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
    use nexus_agent_core::Usage;

    #[test]
    fn results_are_shown_short_and_without_control_characters() {
        let mut step = StepRecord {
            task: TaskId::from_parts(Timestamp::from_millis(1), [1; 10]),
            step: 2,
            action: None,
            status: StepStatus::Tool(ToolStatus::Error),
            content: format!("a\n\u{1b}[2J{}", "y".repeat(900)),
            artifact: None,
            usage: Usage::default(),
            duration: Duration::from_millis(1_500),
        };
        let error = finished(&step).unwrap();
        assert!(error.starts_with("     erro: a\n     \\u{1b}[2Jyyy") && error.ends_with('…'));
        step.status = StepStatus::Tool(ToolStatus::Ok);
        assert_eq!(finished(&step).unwrap(), "     ok, 1.5s");
        step.status = StepStatus::Final;
        assert_eq!(finished(&step), None);
    }
}

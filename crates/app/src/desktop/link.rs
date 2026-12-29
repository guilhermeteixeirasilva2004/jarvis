use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use nexus_agent_adapters::Live;
use nexus_agent_core::{StepRecord, StepStatus, ToolStatus};
use nexus_kernel::Clock;
use nexus_policy_core::{Answer, ApprovalPrompt, ApprovalRequest, Undo, escape_for_terminal};
use nexus_tools_adapters::Summary;

use super::protocol::{ChangedFile, Event};
use crate::View;
use crate::screen::visible;

const POLL: Duration = Duration::from_millis(50);
/// Uma janela travada não pode segurar a tarefa.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_DETAIL: usize = 4_000;

/// O caminho até a janela. Sem uma, o que seria mostrado se perde.
#[derive(Debug, Default)]
pub struct Link {
    client: Mutex<Option<UnixStream>>,
    /// Nunca se repete, nem de uma janela para outra: uma resposta atrasada não
    /// pode aprovar outra ação.
    last_question: AtomicU64,
    /// O modelo escreve algo que não é a resposta de um pedido.
    quiet: AtomicBool,
}

impl Link {
    pub(super) fn attach(&self, stream: UnixStream) -> std::io::Result<()> {
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        *self.client() = Some(stream);
        Ok(())
    }

    pub(super) fn detach(&self) {
        if let Some(stream) = self.client().take() {
            // Acorda quem está lendo dela.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    pub(super) fn send(&self, event: &Event<'_>) {
        let mut line = match serde_json::to_vec(event) {
            Ok(line) => line,
            Err(error) => {
                tracing::error!(%error, "event could not be encoded");
                return;
            }
        };
        line.push(b'\n');
        let mut client = self.client();
        let failed = client
            .as_mut()
            .is_some_and(|stream| stream.write_all(&line).is_err());
        if failed && let Some(stream) = client.take() {
            tracing::warn!("client stopped reading");
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Roda sem mostrar o que o modelo vai escrevendo.
    pub(super) fn quietly<T>(&self, run: impl FnOnce() -> T) -> T {
        self.quiet.store(true, Ordering::Release);
        let result = run();
        self.quiet.store(false, Ordering::Release);
        result
    }

    fn client(&self) -> MutexGuard<'_, Option<UnixStream>> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl View for Link {
    fn live(&self, event: &Live) {
        if self.quiet.load(Ordering::Acquire) {
            return;
        }
        self.send(&match event {
            Live::Started => Event::Thinking,
            Live::Answer(text) => Event::Answer {
                text: visible(text, ""),
            },
            Live::Tool(text) => Event::Tool {
                text: visible(text, ""),
            },
            Live::Finished { writing, .. } => Event::Written {
                tokens_per_second: *writing,
            },
        });
    }

    fn step(&self, step: &StepRecord) {
        let status = match step.status {
            StepStatus::Final | StepStatus::Unknown => return,
            StepStatus::Tool(ToolStatus::Ok) => "ok",
            StepStatus::Tool(ToolStatus::Denied) => "denied",
            StepStatus::Tool(ToolStatus::Error) => "error",
            StepStatus::Rejected => "rejected",
        };
        let mut detail: String = step.content.chars().take(MAX_DETAIL).collect();
        if detail.len() < step.content.len() {
            detail.push('…');
        }
        self.send(&Event::Step {
            number: step.step,
            status,
            seconds: step.duration.as_secs_f64(),
            detail: (!detail.is_empty()).then(|| visible(&detail, "")),
        });
    }

    fn changed(&self, summary: &Summary) {
        if summary.is_empty() {
            return;
        }
        let shown = |paths: &[std::path::PathBuf]| {
            paths
                .iter()
                .map(|path| escape_for_terminal(&path.to_string_lossy()))
                .collect()
        };
        self.send(&Event::Changed {
            created: shown(&summary.created),
            modified: shown(&summary.modified),
            deleted: shown(&summary.deleted),
            restored: shown(&summary.restored),
        });
    }
}

/// Pergunta na janela. Só vale a resposta com o número desta pergunta.
pub(super) struct WindowPrompt<'a> {
    pub link: &'a Link,
    pub decisions: &'a Receiver<(u64, Answer)>,
    pub clock: &'a dyn Clock,
    pub timeout: Duration,
}

impl WindowPrompt<'_> {
    fn wait(&self, id: u64, is_cancelled: &dyn Fn() -> bool) -> Answer {
        let started = self.clock.monotonic();
        while !is_cancelled() {
            if self.clock.monotonic().saturating_sub(started) >= self.timeout {
                return Answer::No;
            }
            match self.decisions.recv_timeout(POLL) {
                Ok((answered, answer)) if answered == id => return answer,
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Answer::No,
            }
        }
        Answer::No
    }
}

impl ApprovalPrompt for WindowPrompt<'_> {
    fn ask(&self, request: ApprovalRequest<'_>, is_cancelled: &dyn Fn() -> bool) -> Answer {
        let id = self.link.last_question.fetch_add(1, Ordering::Relaxed) + 1;
        self.link.send(&Event::Permission {
            id,
            risk: request.risk.as_str(),
            why: nexus_policy_adapters::why(request.risk),
            tool: request.tool.as_str(),
            effects: request.effects,
            files: request.files.iter().map(ChangedFile::from).collect(),
            arguments: escape_for_terminal(request.arguments),
            undo: match request.undo {
                Undo::NotNeeded => "Só lê, não há o que desfazer.",
                Undo::DeleteNote => "Dá para apagar depois, com nexusd notas apagar.",
                Undo::RestoreFiles => "O botão Desfazer volta só os arquivos do projeto.",
                Undo::KeptLocal => "Fica só neste computador. Quem desfaz é você, pelo git.",
                Undo::Impossible => "Não dá para desfazer pelo Nexus.",
            },
        });
        let answer = self.wait(id, is_cancelled);
        self.link.send(&Event::PermissionClosed { id });
        answer
    }
}

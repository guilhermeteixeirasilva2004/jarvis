use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nexus_kernel::{SessionId, TaskId, Timestamp};
use nexus_memory_core::{NewNote, NoteError, NoteText, Source};
use nexus_policy_core::{Answer, escape_for_terminal};
use nexus_tools_adapters::{Undo, UndoStep};

use super::link::{Link, WindowPrompt};
use super::protocol::{Event, PastRequest, Request, SessionItem, UndoItem, VERSION};
use crate::chat::{Chat, ChatError, explain};
use crate::lesson;
use crate::project::Project;
use crate::screen::visible;
use crate::undo::{ago, reason};
use crate::{Conversation, Interrupts};

const POLL: Duration = Duration::from_millis(50);
const MAX_LINE: u64 = 1_048_576;
const MAX_TITLE: usize = 200;

/// `None` sem a pasta de execução do usuário.
#[must_use]
pub fn socket_path(runtime: &Path) -> Option<PathBuf> {
    runtime
        .is_absolute()
        .then(|| runtime.join("nexus/nexus.sock"))
}

/// Só o próprio usuário entra. Quem chama já tem a trava da auditoria, então um
/// soquete que ficou para trás não é de ninguém.
fn listen(path: &Path) -> io::Result<UnixListener> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Uma janela por vez, até alguém pedir para encerrar.
pub struct Service<'a> {
    pub chat: Chat<'a>,
    pub link: &'a Link,
    pub interrupts: &'a Interrupts,
}

/// O projeto e, se for para continuar, a conversa.
struct Wanted {
    project: String,
    session: Option<String>,
}

/// O que uma janela pediu, já separado pela thread que a lê.
struct Inbox {
    requests: Receiver<Result<Request, String>>,
    decisions: Receiver<(u64, Answer)>,
    gone: Arc<AtomicBool>,
}

impl Service<'_> {
    pub fn run(&self, socket: &Path) -> Result<(), ChatError> {
        let listener = listen(socket)?;
        let busy = Arc::new(AtomicBool::new(false));
        let (sender, clients) = channel();
        let taken = Arc::clone(&busy);
        // Aceitar bloqueia; a thread acaba com o processo.
        thread::Builder::new()
            .name("desktop-accept".to_owned())
            .spawn(move || accept(&listener, &taken, &sender))?;
        tracing::info!("waiting for a window");
        while !self.interrupts.is_leaving() {
            match clients.recv_timeout(POLL) {
                Ok(stream) => {
                    metrics::counter!("nexus_desktop_connections_total").increment(1);
                    if let Err(error) = self.attend(stream) {
                        tracing::warn!(%error, "window connection failed");
                    }
                    self.link.detach();
                    busy.store(false, Ordering::Release);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = fs::remove_file(socket);
        Ok(())
    }

    fn attend(&self, stream: UnixStream) -> io::Result<()> {
        let inbox = read_from(stream.try_clone()?, self.interrupts.clone())?;
        self.link.attach(stream)?;
        self.link.send(&Event::Hello {
            version: VERSION,
            model: &self.chat.config.model_name(),
            window_tokens: self.chat.config.budget.window_tokens,
        });
        let mut wanted = None;
        loop {
            let Wanted { project, session } = match wanted.take() {
                Some(wanted) => wanted,
                None => match self.next(&inbox) {
                    Some(Request::Open { project, session }) => Wanted { project, session },
                    Some(_) => {
                        self.error("escolha um projeto primeiro");
                        continue;
                    }
                    None => return Ok(()),
                },
            };
            let session = match session.as_deref().map(str::parse::<SessionId>).transpose() {
                Ok(session) => session,
                Err(_) => {
                    self.error("não entendi qual conversa abrir");
                    continue;
                }
            };
            match self.talk(Path::new(&project), session, &inbox) {
                Ok(next) => match next {
                    Some(next) => wanted = Some(next),
                    None => return Ok(()),
                },
                Err(error) => self.error(&error.to_string()),
            }
        }
    }

    /// Devolve o próximo projeto, ou `None` se a janela foi embora.
    fn talk(
        &self,
        directory: &Path,
        session: Option<SessionId>,
        inbox: &Inbox,
    ) -> Result<Option<Wanted>, ChatError> {
        let prompt = WindowPrompt {
            link: self.link,
            decisions: &inbox.decisions,
            clock: self.chat.clock,
            timeout: self.chat.config.policy.approval_timeout,
        };
        self.chat
            .open(directory, session, &prompt, |project, conversation| {
                self.link.send(&Event::Ready {
                    project: &escape_for_terminal(&conversation.project),
                    no_commands: project.commands.as_ref().err().map(ToString::to_string),
                    notices: &project.servers.notices,
                    session: conversation.session.to_string(),
                    history: self.history(conversation.session),
                });
                self.converse(project, conversation, inbox)
            })
    }

    fn converse(
        &self,
        project: &Project,
        conversation: &Conversation<'_>,
        inbox: &Inbox,
    ) -> Option<Wanted> {
        let mut shown = None;
        let mut proposed = None;
        while let Some(request) = self.next(inbox) {
            match request {
                Request::Open { project, session } => return Some(Wanted { project, session }),
                Request::Sessions {} => self.sessions(&conversation.project),
                Request::DeleteSession { session } => {
                    if self.delete_session(conversation, &session) {
                        // A conversa aberta sumiu: começa outra no mesmo projeto.
                        let project = conversation.project.clone();
                        return Some(Wanted {
                            project,
                            session: None,
                        });
                    }
                    self.sessions(&conversation.project);
                }
                Request::Rate { task, helped } => {
                    if let Some(id) = self.rate(conversation.session, &task, helped) {
                        proposed = self.lesson(id, inbox);
                        self.link.send(&Event::Lesson {
                            task,
                            text: proposed.as_ref().map(ToString::to_string),
                        });
                    }
                }
                Request::SaveLesson { text } => {
                    self.save_lesson(conversation, &text, proposed.as_ref());
                }
                Request::Ask { text } => {
                    shown = None;
                    self.ask(conversation, &text, inbox);
                }
                Request::Undo {} => shown = self.preview_undo(project),
                Request::ConfirmUndo {} => match shown.take() {
                    Some(action) => self.undo(project, action, &conversation.project),
                    None => self.error("não há nada mostrado para desfazer"),
                },
                // A thread que lê já cuidou destes.
                Request::Decide { .. } | Request::Cancel {} | Request::Quit {} => {}
            }
        }
        None
    }

    fn ask(&self, conversation: &Conversation<'_>, text: &str, inbox: &Inbox) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let task = self.interrupts.begin_task();
        // A janela pode ter fechado antes de haver uma tarefa para cancelar.
        if inbox.gone.load(Ordering::Acquire) {
            task.cancel();
        }
        self.link.send(&Event::Started);
        let result = conversation.ask(text, &task);
        self.interrupts.end_task();
        match result {
            Ok(report) => self.link.send(&Event::Finished {
                task: Some(report.task.to_string()),
                guess: self.guess(report.task),
                untested: report.untested,
                stopped: report.answer.is_none().then(|| explain(report.reason)),
                answer: report.answer.map(|answer| visible(&answer, "")),
            }),
            Err(error) => {
                self.error(&format!("pedido grande demais: {error}"));
                self.link.send(&Event::Finished {
                    task: None,
                    guess: None,
                    answer: None,
                    stopped: Some("pedido grande demais"),
                    untested: false,
                });
            }
        }
    }

    fn history(&self, session: SessionId) -> Vec<PastRequest> {
        // Se não der para ler, o laço recusa o próximo pedido e diz o motivo.
        let past = self.chat.store.tasks(session).unwrap_or_default();
        past.into_iter()
            .map(|(id, task)| PastRequest {
                task: id,
                helped: task.helped,
                guess: task.guess,
                request: visible(&task.request, ""),
                answer: task.answer.map(|answer| visible(&answer, "")),
            })
            .collect()
    }

    fn sessions(&self, workspace: &str) {
        match self.chat.store.sessions(workspace) {
            Ok(all) => self.link.send(&Event::Sessions {
                all: all
                    .into_iter()
                    .map(|session| SessionItem {
                        id: session.id,
                        title: escape_for_terminal(
                            &session.title.chars().take(MAX_TITLE).collect::<String>(),
                        ),
                        last_used: session.last_used,
                    })
                    .collect(),
            }),
            Err(error) => self.error(&error.to_string()),
        }
    }

    /// `true` se a conversa apagada é a que está aberta.
    fn delete_session(&self, conversation: &Conversation<'_>, session: &str) -> bool {
        let Ok(session) = session.parse::<SessionId>() else {
            self.error("não entendi qual conversa apagar");
            return false;
        };
        let deleted = self
            .chat
            .store
            .delete_session(session, &conversation.project);
        match deleted {
            Ok(true) => return session == conversation.session,
            Ok(false) => self.error("essa conversa não existe mais"),
            Err(error) => self.error(&error.to_string()),
        }
        false
    }

    /// Sem palpite, a janela só pergunta.
    fn guess(&self, task: TaskId) -> Option<bool> {
        self.chat.store.episode(task).ok().flatten()?.guess
    }

    /// A tarefa, se a nota foi guardada.
    fn rate(&self, session: SessionId, task: &str, helped: bool) -> Option<TaskId> {
        let id = task.parse::<TaskId>().ok();
        let rated = id.map_or(Ok(false), |id| self.chat.store.rate(session, id, helped));
        match rated {
            Ok(true) => {
                let helped = if helped { "yes" } else { "no" };
                metrics::counter!("nexus_task_feedback_total", "helped" => helped).increment(1);
                return id;
            }
            Ok(false) => self.error("não achei a tarefa que você avaliou"),
            Err(error) => self.error(&error.to_string()),
        }
        None
    }

    /// Só uma tarefa que fez algo tem o que ensinar.
    fn lesson(&self, task: TaskId, inbox: &Inbox) -> Option<NoteText> {
        let episode = self.chat.store.episode(task).unwrap_or_else(|error| {
            tracing::warn!(%error, "no lesson without the task");
            None
        })?;
        let cancel = self.interrupts.begin_task();
        if inbox.gone.load(Ordering::Acquire) {
            cancel.cancel();
        }
        let lesson = self
            .link
            .quietly(|| lesson::propose(self.chat.model, &episode, &cancel));
        self.interrupts.end_task();
        lesson
    }

    /// Quem aprova é o usuário, ao mandar guardar. Se ele mudou o texto, a nota é
    /// dele.
    fn save_lesson(
        &self,
        conversation: &Conversation<'_>,
        text: &str,
        proposed: Option<&NoteText>,
    ) {
        let text = match NoteText::parse(text) {
            Ok(text) => text,
            Err(error) => {
                self.error(&format!("não guardei a lição: {}", problem(error)));
                return;
            }
        };
        let source = if proposed == Some(&text) {
            Source::Agent
        } else {
            Source::User
        };
        let note = NewNote {
            project: Some(conversation.project.clone()),
            text,
            source,
            at: self.chat.clock.now(),
        };
        match conversation.memory.save(&note) {
            Ok(_) => {
                metrics::counter!("nexus_lessons_total", "result" => "saved").increment(1);
                self.link.send(&Event::LessonSaved);
            }
            Err(error) => self.error(&format!("não guardei a lição: {error}")),
        }
    }

    fn preview_undo(&self, project: &Project) -> Option<Undo> {
        let files = &project.files;
        match files.history.last_action(&files.workspace) {
            Ok(Some(action)) => {
                let title: String = action.title.chars().take(MAX_TITLE).collect();
                self.link.send(&Event::UndoPreview {
                    title: escape_for_terminal(&title),
                    when: ago(action.when),
                    interrupted: action.interrupted,
                    steps: items(&action.steps),
                });
                Some(action)
            }
            Ok(None) => {
                self.link.send(&Event::NothingToUndo);
                None
            }
            Err(error) => {
                self.error(&format!("não consegui ler o histórico: {error}"));
                None
            }
        }
    }

    fn undo(&self, project: &Project, action: Undo, workspace: &str) {
        let files = &project.files;
        let when = timestamp(action.when);
        match files.history.undo(&files.workspace, action) {
            Ok(left) => {
                // Só melhora o palpite: o que foi desfeito já voltou.
                if let Err(error) = self.chat.store.mark_undone(workspace, when) {
                    tracing::warn!(%error, "the undone task was not marked");
                }
                self.link.send(&Event::Undone { left: items(&left) });
            }
            Err(error) => self.error(&format!("não consegui desfazer: {error}")),
        }
    }

    /// `None` se a janela fechou ou é hora de encerrar.
    fn next(&self, inbox: &Inbox) -> Option<Request> {
        while !self.interrupts.is_leaving() {
            match inbox.requests.recv_timeout(POLL) {
                Ok(Ok(request)) => return Some(request),
                Ok(Err(error)) => self.error(&error),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        None
    }

    fn error(&self, text: &str) {
        self.link.send(&Event::Error {
            text: visible(text, ""),
        });
    }
}

fn timestamp(when: SystemTime) -> Timestamp {
    let since = when.duration_since(UNIX_EPOCH).unwrap_or_default();
    Timestamp::from_millis(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

const fn problem(error: NoteError) -> &'static str {
    match error {
        NoteError::Empty => "ela está vazia",
        NoteError::TooLong => "passa de 500 letras",
        NoteError::Control => "tem caracteres invisíveis",
        NoteError::Secret => "parece ter uma senha ou chave, e isso o Nexus nunca guarda",
    }
}

fn items(steps: &[UndoStep]) -> Vec<UndoItem> {
    steps
        .iter()
        .map(|step| UndoItem {
            path: escape_for_terminal(&step.path().to_string_lossy()),
            deletes: step.deletes(),
            problem: step.problem.map(reason),
        })
        .collect()
}

fn accept(listener: &UnixListener, busy: &AtomicBool, clients: &Sender<UnixStream>) {
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                tracing::error!(%error, "no more windows will be accepted");
                return;
            }
        };
        if busy.swap(true, Ordering::AcqRel) {
            let line = serde_json::to_string(&Event::Busy).unwrap_or_default();
            let _ = writeln!(stream, "{line}");
        } else if clients.send(stream).is_err() {
            return;
        }
    }
}

/// Lê em outra thread, para que cancelar funcione durante uma tarefa.
fn read_from(stream: UnixStream, interrupts: Interrupts) -> io::Result<Inbox> {
    let (requests, received) = channel();
    let (decisions, decided) = channel();
    let gone = Arc::new(AtomicBool::new(false));
    let left = Arc::clone(&gone);
    thread::Builder::new()
        .name("desktop-read".to_owned())
        .spawn(move || {
            let mut stream = BufReader::new(stream);
            while let Some(line) = next_line(&mut stream) {
                let sent = match serde_json::from_slice(&line) {
                    Ok(Request::Cancel {}) => {
                        interrupts.cancel_task();
                        Ok(())
                    }
                    Ok(Request::Quit {}) => {
                        interrupts.leave();
                        Ok(())
                    }
                    Ok(Request::Decide { id, answer }) => {
                        decisions.send((id, answer.into())).map_err(|_| ())
                    }
                    Ok(request) => requests.send(Ok(request)).map_err(|_| ()),
                    Err(error) => requests
                        .send(Err(format!("mensagem que não entendi: {error}")))
                        .map_err(|_| ()),
                };
                if sent.is_err() {
                    break;
                }
            }
            // Ninguém mais vê nem responde: a tarefa não continua sozinha.
            left.store(true, Ordering::Release);
            interrupts.cancel_task();
        })?;
    Ok(Inbox {
        requests: received,
        decisions: decided,
        gone,
    })
}

/// `None` no fim, em erro ou com uma linha grande demais.
fn next_line(stream: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    stream.take(MAX_LINE).read_until(b'\n', &mut line).ok()?;
    (line.pop() == Some(b'\n')).then_some(line)
}

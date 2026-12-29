use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};

use nexus_agent_adapters::SqliteSessionStore;
use nexus_agent_core::{
    Agent, CallLimits, CancelToken, ContextBudget, Limits, Message, ModelError, ModelGateway,
    ModelOutput, ModelReply, ModelRequest, Ports, Randomness, StopReason, Usage,
};
use nexus_app::chat::converse;
use nexus_app::{
    Conversation, GuardedTools, Interrupts, PolicyBridge, Remember, Screen, database, past_tasks,
};
use nexus_kernel::{ManualClock, SessionId, Timestamp};
use nexus_memory_adapters::SqliteMemoryStore;
use nexus_policy_adapters::SqliteAuditLog;
use nexus_policy_core::{Answer, ApprovalPrompt, ApprovalRequest, Policy, Rules};
use nexus_tools_core::ToolService;
use rusqlite::Connection;

const START: Timestamp = Timestamp::from_millis(1_798_416_000_000);

/// Sorteio, banco e respostas que valem para todas as sessões de um teste.
pub struct World {
    base: PathBuf,
    answer: Answer,
    asked: RefCell<Vec<String>>,
    status_when_asked: RefCell<Vec<String>>,
    counter: Cell<u8>,
}

struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Uma sessão aberta.
pub struct Talk<'a> {
    conversation: Conversation<'a>,
    model: &'a Scripted,
}

#[derive(Default)]
struct Scripted {
    interrupts: Interrupts,
    /// Quantos Ctrl+C chegam durante cada resposta, da última para a primeira.
    presses: RefCell<Vec<u8>>,
    /// Digita mais uma linha logo antes do primeiro Ctrl+C.
    keyboard: RefCell<Option<Sender<String>>>,
    replies: RefCell<Vec<String>>,
    seen: RefCell<String>,
}

impl ModelGateway for Scripted {
    fn complete(
        &self,
        request: ModelRequest<'_>,
        _: CallLimits<'_>,
    ) -> Result<ModelReply, ModelError> {
        *self.seen.borrow_mut() = request
            .messages
            .iter()
            .filter_map(|message| match message {
                Message::User(text) | Message::Answer(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let presses = self.presses.borrow_mut().pop().unwrap_or(0);
        if let Some(keyboard) = self.keyboard.take().filter(|_| presses > 0) {
            keyboard.send("digitado cedo demais".to_owned()).unwrap();
        }
        for _ in 0..presses {
            assert!(!self.interrupts.press());
        }
        let output = self.replies.borrow_mut().pop().map_or_else(
            || ModelOutput::Text("fim".to_owned()),
            |json| ModelOutput::ToolCall { json },
        );
        Ok(ModelReply {
            output,
            usage: Usage::default(),
        })
    }
}

impl Randomness for World {
    fn bytes(&self) -> [u8; 10] {
        self.counter.set(self.counter.get() + 1);
        [self.counter.get(); 10]
    }
}

impl ApprovalPrompt for World {
    fn ask(&self, request: ApprovalRequest<'_>, _: &dyn Fn() -> bool) -> Answer {
        self.asked.borrow_mut().extend_from_slice(request.effects);
        let status = self.text("SELECT status FROM agent_steps");
        self.status_when_asked.borrow_mut().push(status);
        self.answer
    }
}

impl Talk<'_> {
    /// O modelo pede cada ação em ordem e depois responde com texto.
    pub fn ask(&self, request: &str, actions: &[&str]) -> StopReason {
        *self.model.replies.borrow_mut() = actions.iter().rev().map(|a| (*a).to_owned()).collect();
        self.conversation
            .ask(request, &CancelToken::default())
            .unwrap()
            .reason
    }

    /// `None` se o pedido não cabe no contexto.
    pub fn try_ask(&self, request: &str) -> Option<StopReason> {
        let report = self.conversation.ask(request, &CancelToken::default());
        report.ok().map(|report| report.reason)
    }

    /// Digita cada linha, com tantos Ctrl+C durante cada resposta do modelo.
    pub fn type_and_press(&self, lines: &[&str], presses: &[u8]) -> String {
        *self.model.presses.borrow_mut() = presses.iter().rev().copied().collect();
        self.type_lines(lines)
    }

    /// Um Ctrl+C depois de tudo sai da conversa?
    pub fn press_leaves(&self) -> bool {
        self.model.interrupts.press();
        self.model.interrupts.is_leaving()
    }

    /// Digita cada linha e devolve a tela.
    pub fn type_lines(&self, lines: &[&str]) -> String {
        let (keyboard, typed) = channel();
        for line in lines {
            keyboard.send((*line).to_owned()).unwrap();
        }
        // Guardado, o teclado aberto faria a conversa esperar para sempre.
        if !self.model.presses.borrow().is_empty() {
            *self.model.keyboard.borrow_mut() = Some(keyboard);
        } else {
            drop(keyboard);
        }
        let screen = Rc::new(RefCell::default());
        converse(
            &self.conversation,
            &typed,
            &Screen::new(Box::new(Shared(Rc::clone(&screen)))),
            &self.model.interrupts,
        )
        .unwrap();
        String::from_utf8(screen.take()).unwrap()
    }

    /// O que o modelo leu por último, sem as instruções.
    pub fn seen(&self) -> String {
        self.model.seen.borrow().clone()
    }
}

impl World {
    pub fn new(test: &str, answer: Answer) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("talk_{test}"));
        let _ = fs::remove_dir_all(&base);
        database::prepare(&base.join("nexus.db")).unwrap();
        Self {
            base,
            answer,
            asked: RefCell::default(),
            status_when_asked: RefCell::default(),
            counter: Cell::new(0),
        }
    }

    /// Abre tudo do zero, como em uma nova partida.
    pub fn talk(&self, session: u8, project: &str, run: impl FnOnce(&Talk<'_>)) {
        let clock = ManualClock::new(START);
        let path = self.base.join("nexus.db");
        let audit = SqliteAuditLog::open(&self.base.join("auditoria")).unwrap();
        let store = SqliteSessionStore::open(&path, "m".to_owned()).unwrap();
        let memory = SqliteMemoryStore::open(&path).unwrap();
        let rules = Rules {
            workspace: format!("/{project}"),
            home: "/casa".to_owned(),
            allowed_programs: vec![],
            server_tools: std::collections::BTreeMap::new(),
        };
        let remember = Remember::new(&memory, &clock, rules.workspace.clone()).unwrap();
        let guard = PolicyBridge(Policy::new(rules.clone(), self, &audit, &clock));
        let tools = GuardedTools(ToolService {
            tools: vec![Box::new(remember)],
            guard: &guard,
            clock: &clock,
        });
        let model = Scripted::default();
        let session = SessionId::from_parts(START, [session; 10]);
        store
            .create_session(session, &rules.workspace, START)
            .unwrap();
        run(&Talk {
            conversation: Conversation {
                agent: Agent {
                    ports: Ports {
                        model: &model,
                        tools: &tools,
                        store: &store,
                        clock: &clock,
                        random: self,
                    },
                    limits: Limits::default(),
                    budget: ContextBudget::default(),
                },
                session,
                facts: &String::new,
                overview: &|| "files:\nmain.rs\n".to_owned(),
                past_tasks: &|request| past_tasks(&store, &rules.workspace, session, request),
                memory: &memory,
                project: rules.workspace.clone(),
            },
            model: &model,
        });
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }

    pub fn status_when_asked(&self) -> Vec<String> {
        self.status_when_asked.borrow().clone()
    }

    fn connect(&self) -> Connection {
        Connection::open(self.base.join("nexus.db")).unwrap()
    }

    pub fn sql(&self, command: &str) {
        self.connect().execute_batch(command).unwrap();
    }

    pub fn text(&self, query: &str) -> String {
        self.connect()
            .query_row(query, [], |row| row.get(0))
            .unwrap()
    }

    pub fn count(&self, table: &str) -> i64 {
        self.connect()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

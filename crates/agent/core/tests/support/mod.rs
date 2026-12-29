use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

use nexus_agent_core::{
    Action, Agent, CallLimits, CancelToken, ContextBudget, Execution, Flow, Limits, Message,
    ModelError, ModelGateway, ModelOutput, ModelReply, ModelRequest, PastTask, Ports, Randomness,
    RequestTooLarge, SessionStore, StepRecord, StepStatus, StopReason, StoreError, TaskInput,
    TaskRecord, TaskReport, ToolExecutor, ToolOutcome, ToolSpec, Usage, Work,
};
use nexus_kernel::{Clock, ErrorCode, ManualClock, SessionId, TaskId, Timestamp, ToolError};

type Reply = Result<ModelOutput, ModelError>;

pub fn text(content: &str) -> Reply {
    Ok(ModelOutput::Text(content.to_owned()))
}

pub fn raw(json: &str) -> Reply {
    Ok(ModelOutput::ToolCall {
        json: json.to_owned(),
    })
}

pub fn call(tool: &str, argument: u32) -> Reply {
    raw(&format!(
        r#"{{"tool":"{tool}","arguments":{{"n":{argument}}}}}"#
    ))
}

/// Devolve as respostas do roteiro e guarda o que recebeu.
pub struct ScriptedModel {
    replies: RefCell<VecDeque<Reply>>,
    requests: RefCell<Vec<Vec<Message>>>,
    time_left: RefCell<Vec<Duration>>,
    pub takes: Duration,
    pub cancels: Option<CancelToken>,
}

impl ScriptedModel {
    pub fn requests(&self) -> Vec<Vec<Message>> {
        self.requests.borrow().clone()
    }

    pub fn time_left(&self) -> Vec<Duration> {
        self.time_left.borrow().clone()
    }

    pub fn saw(&self, request: usize, needle: &str) -> bool {
        self.requests()[request]
            .iter()
            .any(|message| match message {
                Message::System(text)
                | Message::User(text)
                | Message::Answer(text)
                | Message::ToolResult { text, .. } => text.contains(needle),
                Message::ToolCall(_) => false,
            })
    }
}

pub struct FakeTools {
    executed: Cell<usize>,
    pub content: String,
    /// Acrescenta o número da execução, para cada resultado ser diferente.
    pub numbered: bool,
    pub error: Option<ErrorCode>,
    pub flow: Flow,
    pub waits: Duration,
}

/// `write_file` muda código e `run_command` roda algo.
fn work(tool: &str) -> Work {
    match tool {
        "write_file" => Work::ChangedCode,
        "run_command" => Work::RanProgram,
        _ => Work::Other,
    }
}

#[derive(Default)]
pub struct FakeStore {
    writes: Cell<usize>,
    statuses: RefCell<Vec<StepStatus>>,
    finished: RefCell<Vec<StopReason>>,
    pending: Cell<Option<u32>>,
    pub past: Vec<PastTask>,
    pub cannot_load: bool,
    /// Número da gravação que falha, a partir de 1.
    pub fails_at: Option<usize>,
}

impl FakeStore {
    fn write(&self) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        if self.fails_at == Some(self.writes.get()) {
            return Err(StoreError("disco cheio".to_owned()));
        }
        Ok(())
    }
}

impl SessionStore for FakeStore {
    fn load(&self, _: SessionId) -> Result<Vec<PastTask>, StoreError> {
        if self.cannot_load {
            return Err(StoreError("ilegível".to_owned()));
        }
        Ok(self.past.clone())
    }

    fn begin(&self, step: &StepRecord) -> Result<(), StoreError> {
        assert_eq!(step.status, StepStatus::Unknown);
        self.write()?;
        self.pending.set(Some(step.step));
        Ok(())
    }

    fn start_task(&self, _: &TaskRecord) -> Result<(), StoreError> {
        self.write()
    }

    fn append(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.write()?;
        self.statuses.borrow_mut().push(step.status);
        assert_eq!(self.statuses.borrow().len(), step.step as usize);
        Ok(())
    }

    fn finish_task(&self, _: TaskId, reason: StopReason, _: Timestamp) -> Result<(), StoreError> {
        self.write()?;
        self.finished.borrow_mut().push(reason);
        Ok(())
    }
}

struct Counter(Cell<u8>);

impl Randomness for Counter {
    fn bytes(&self) -> [u8; 10] {
        self.0.set(self.0.get().wrapping_add(1));
        [self.0.get(); 10]
    }
}

pub struct World {
    clock: ManualClock,
    pub cancel: CancelToken,
    pub model: ScriptedModel,
    pub tools: FakeTools,
    pub store: FakeStore,
    pub notes: Vec<String>,
}

/// Junta o adaptador falso ao relógio que ele faz andar.
struct Timed<'a, T>(&'a T, &'a ManualClock);

impl ModelGateway for Timed<'_, ScriptedModel> {
    fn complete(
        &self,
        request: ModelRequest<'_>,
        limits: CallLimits<'_>,
    ) -> Result<ModelReply, ModelError> {
        let model = self.0;
        model.requests.borrow_mut().push(request.messages.to_vec());
        model.time_left.borrow_mut().push(limits.time_left);
        self.1.advance(model.takes);
        if let Some(cancel) = &model.cancels {
            cancel.cancel();
        }
        let output = model
            .replies
            .borrow_mut()
            .pop_front()
            .expect("o laço pediu mais respostas que o roteiro")?;
        Ok(ModelReply {
            output,
            usage: Usage::default(),
        })
    }
}

impl ToolExecutor for Timed<'_, FakeTools> {
    fn available(&self) -> Vec<ToolSpec> {
        vec![]
    }

    fn execute(&self, action: &Action, _: CallLimits<'_>) -> Execution {
        let tools = self.0;
        tools.executed.set(tools.executed.get() + 1);
        self.1.advance(tools.waits);
        Execution {
            outcome: ToolOutcome {
                content: if tools.numbered {
                    format!("{} {}", tools.content, tools.executed.get())
                } else {
                    tools.content.clone()
                },
                error: tools.error.map(|code| ToolError {
                    code,
                    message: "motivo".to_owned(),
                }),
                ..ToolOutcome::default()
            },
            waited_for_user: tools.waits,
            flow: tools.flow,
            work: work(action.proposal.tool.as_str()),
        }
    }
}

impl World {
    pub fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        Self {
            clock: ManualClock::new(Timestamp::from_millis(1_798_416_000_000)),
            cancel: CancelToken::default(),
            model: ScriptedModel {
                replies: RefCell::new(replies.into_iter().collect()),
                requests: RefCell::default(),
                time_left: RefCell::default(),
                takes: Duration::ZERO,
                cancels: None,
            },
            tools: FakeTools {
                executed: Cell::new(0),
                content: "conteúdo".to_owned(),
                numbered: false,
                error: None,
                flow: Flow::Continue,
                waits: Duration::ZERO,
            },
            store: FakeStore::default(),
            notes: vec![],
        }
    }

    pub fn run(&self) -> TaskReport {
        self.try_run("pedido").unwrap()
    }

    pub fn try_run(&self, request: &str) -> Result<TaskReport, RequestTooLarge> {
        let random = Counter(Cell::new(0));
        let agent = Agent {
            ports: Ports {
                model: &Timed(&self.model, &self.clock),
                tools: &Timed(&self.tools, &self.clock),
                store: &self.store,
                clock: &self.clock,
                random: &random,
            },
            limits: Limits::default(),
            budget: ContextBudget::default(),
        };
        let session = SessionId::from_parts(self.clock.now(), random.bytes());
        let input = TaskInput {
            session,
            request,
            facts: "",
            project: "",
            notes: &self.notes,
            past_tasks: "",
        };
        agent.run(input, &self.cancel)
    }

    pub fn executed(&self) -> usize {
        self.tools.executed.get()
    }

    pub fn statuses(&self) -> Vec<StepStatus> {
        self.store.statuses.borrow().clone()
    }

    /// Último passo anunciado antes de executar.
    pub fn pending(&self) -> Option<u32> {
        self.store.pending.get()
    }

    pub fn finished(&self) -> Vec<StopReason> {
        self.store.finished.borrow().clone()
    }
}

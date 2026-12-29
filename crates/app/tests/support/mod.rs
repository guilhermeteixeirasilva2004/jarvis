use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use nexus_agent_core::{
    Agent, CallLimits, CancelToken, ContextBudget, Limits, ModelError, ModelGateway, ModelOutput,
    ModelReply, ModelRequest, PastTask, Ports, Randomness, SessionStore, StepRecord, StopReason,
    StoreError, TaskInput, TaskRecord, Usage,
};
use nexus_app::config::Config;
use nexus_app::paths::Paths;
use nexus_app::project::Project;
use nexus_app::{GuardedTools, PolicyBridge};
use nexus_kernel::{Effect, ManualClock, SessionId, TaskId, Timestamp, ToolError};
use nexus_policy_adapters::SqliteAuditLog;
use nexus_policy_core::{Answer, ApprovalPrompt, ApprovalRequest, Policy};
use nexus_tools_core::{
    Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput, ToolService,
};

pub struct World {
    base: PathBuf,
    audit_dir: PathBuf,
    pub project: PathBuf,
    answer: Answer,
    replies: RefCell<Vec<String>>,
    ran: RefCell<Vec<String>>,
    statuses: RefCell<Vec<&'static str>>,
    contents: RefCell<Vec<String>>,
    counter: Cell<u8>,
    /// A auditoria falha entre a autorização e o resultado.
    pub breaks_while_running: bool,
    pub real_commands: bool,
    /// Servidores externos, como ficam no `config.toml`.
    pub servers: String,
}

struct FakeCommand<'a>(&'a World, ToolDefinition);

#[derive(serde::Deserialize)]
struct Command {
    program: String,
    args: Vec<String>,
}

impl Tool for FakeCommand<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.1
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let Command { program, args } = serde_json::from_str(arguments).unwrap();
        Ok(vec![Effect::RunProgram { program, args }])
    }

    fn run(&self, action: Authorized<'_>, _: RunLimits<'_>) -> Result<ToolOutput, ToolFailure> {
        self.0.ran.borrow_mut().push(action.arguments().to_owned());
        if self.0.breaks_while_running {
            self.0.break_audit();
        }
        Ok(ToolOutput::default())
    }
}

impl ModelGateway for World {
    fn complete(&self, _: ModelRequest<'_>, _: CallLimits<'_>) -> Result<ModelReply, ModelError> {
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

impl SessionStore for World {
    fn load(&self, _: SessionId) -> Result<Vec<PastTask>, StoreError> {
        Ok(vec![])
    }

    fn begin(&self, _: &StepRecord) -> Result<(), StoreError> {
        Ok(())
    }

    fn start_task(&self, _: &TaskRecord) -> Result<(), StoreError> {
        Ok(())
    }

    fn append(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.statuses.borrow_mut().push(step.status.as_str());
        self.contents.borrow_mut().push(step.content.clone());
        Ok(())
    }

    fn finish_task(&self, _: TaskId, _: StopReason, _: Timestamp) -> Result<(), StoreError> {
        Ok(())
    }
}

impl Randomness for World {
    fn bytes(&self) -> [u8; 10] {
        self.counter.set(self.counter.get() + 1);
        [self.counter.get(); 10]
    }
}

impl ApprovalPrompt for World {
    fn ask(&self, _: ApprovalRequest<'_>, _: &dyn Fn() -> bool) -> Answer {
        self.answer
    }
}

impl World {
    pub fn new(test: &str, answer: Answer) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("loop_{test}"));
        let _ = fs::remove_dir_all(&base);
        let project = base.join("projeto");
        fs::create_dir_all(project.join(".git/hooks")).unwrap();
        fs::create_dir_all(base.join("casa")).unwrap();
        fs::write(project.join(".env"), "SENHA=1").unwrap();
        fs::write(project.join("a.rs"), "a - b").unwrap();
        Self {
            audit_dir: base.join("auditoria"),
            base,
            project,
            answer,
            replies: RefCell::default(),
            ran: RefCell::default(),
            statuses: RefCell::default(),
            contents: RefCell::default(),
            counter: Cell::new(0),
            breaks_while_running: false,
            real_commands: false,
            servers: String::new(),
        }
    }

    /// Uma pasta no lugar do arquivo temporário impede atualizar o `head`.
    pub fn break_audit(&self) {
        fs::create_dir_all(self.audit_dir.join("head.tmp")).unwrap();
    }

    pub fn open_as_project(&self, directory: &str) -> std::io::Result<Project> {
        let config = Config::parse(&format!(
            "[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{}\"\n{}",
            "a".repeat(64),
            self.servers
        ))
        .unwrap();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap();
        let mut paths = Paths::new(self.base.join("casa"), runtime.into());
        paths.launcher = env!("CARGO_BIN_EXE_nexusd").into();
        Project::open(&self.base.join(directory), &paths, &config)
    }

    /// O modelo pede cada ação em ordem e depois responde com texto.
    pub fn run(&self, actions: &[&str]) -> StopReason {
        *self.replies.borrow_mut() = actions.iter().rev().map(|a| (*a).to_owned()).collect();
        let clock = ManualClock::new(Timestamp::from_millis(1_798_416_000_000));
        let audit = SqliteAuditLog::open(&self.audit_dir).unwrap();
        let project = self.open_as_project("projeto").unwrap();
        let rules = project.rules.clone();
        let guard = PolicyBridge(Policy::new(rules, self, &audit, &clock));
        let definition = ToolDefinition {
            name: "run_command".parse().unwrap(),
            description: "Run a program.".to_owned(),
            input_schema: "{}".to_owned(),
        };
        let tools = GuardedTools(ToolService {
            tools: {
                if self.real_commands {
                    project.tools().unwrap()
                } else {
                    let mut tools = project.files.tools().unwrap();
                    tools.push(Box::new(FakeCommand(self, definition)));
                    tools
                }
            },
            guard: &guard,
            clock: &clock,
        });
        let agent = Agent {
            ports: Ports {
                model: self,
                tools: &tools,
                store: self,
                clock: &clock,
                random: self,
            },
            limits: Limits::default(),
            budget: ContextBudget::default(),
        };
        let session = SessionId::from_parts(Timestamp::from_millis(1), [1; 10]);
        agent
            .run(
                TaskInput {
                    session,
                    request: "pedido",
                    facts: "",
                    project: "",
                    notes: &[],
                    past_tasks: "",
                },
                &CancelToken::default(),
            )
            .unwrap()
            .reason
    }

    pub fn ran(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }

    pub fn statuses(&self) -> Vec<&'static str> {
        self.statuses.borrow().clone()
    }

    pub fn contents(&self) -> Vec<String> {
        self.contents.borrow().clone()
    }

    pub fn audited(&self) -> Vec<String> {
        let connection = rusqlite::Connection::open(self.audit_dir.join("2026-12.db")).unwrap();
        let mut statement = connection
            .prepare("SELECT event || ' ' || risk FROM audit_events ORDER BY seq")
            .unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }
}

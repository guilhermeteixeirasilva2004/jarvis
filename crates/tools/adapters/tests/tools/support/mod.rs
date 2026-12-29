use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use nexus_kernel::{ActionId, Effect, ErrorCode, ManualClock, Timestamp};
use nexus_tools_adapters::{
    Artifacts, Commands, FileLimits, FileTools, GitTools, History, Sandbox, SandboxSettings, Seen,
    ServerHost, ServerSettings, Servers, TestLock, Workspace,
};
use nexus_tools_core::{
    ActionRequest, AuditUnavailable, Authorization, Decision, MemoryGauge, MemoryUnreadable,
    PolicyGuard, RunLimits, ToolCall, ToolFailure, ToolOutput, ToolService,
};

use serde_json::json;

/// Um projeto em disco, com uma pasta de fora que ninguém pode alcançar. A
/// política falsa aceita tudo: aqui se testa o que as ferramentas seguram
/// sozinhas.
pub struct Project {
    base: PathBuf,
    files: FileTools,
    commands: Option<Commands>,
    git: Option<GitTools>,
    pub servers: Servers,
    next_id: Cell<u8>,
    effects: RefCell<Vec<Effect>>,
    /// Executado depois da autorização e antes da ação.
    pub meanwhile: Option<fn(&Path)>,
    pub cancelled: bool,
    /// Memória livre que o próximo comando vai ver, em MB.
    pub free_mb: Rc<Cell<u64>>,
}

struct FakeMemory(Rc<Cell<u64>>);

impl MemoryGauge for FakeMemory {
    fn available_mb(&self) -> Result<u64, MemoryUnreadable> {
        Ok(self.0.get())
    }
}

impl PolicyGuard for Project {
    fn authorize(&self, request: ActionRequest<'_>, _: &dyn Fn() -> bool) -> Authorization {
        *self.effects.borrow_mut() = request.effects.to_vec();
        if let Some(meanwhile) = self.meanwhile {
            meanwhile(&self.root());
        }
        Authorization {
            decision: Decision::Allow,
            waited_for_user: Duration::ZERO,
        }
    }

    fn record_result(&self, _: ActionRequest<'_>, _: bool) -> Result<(), AuditUnavailable> {
        Ok(())
    }
}

impl Project {
    pub fn new(test: &str) -> Self {
        Self::with_limits(test, FileLimits::default())
    }

    pub fn with_limits(test: &str, limits: FileLimits) -> Self {
        // A pasta comum dos testes fica dentro do repositório do Nexus.
        let folder = if test.starts_with("alone_") {
            std::env::temp_dir()
        } else {
            env!("CARGO_TARGET_TMPDIR").into()
        };
        let base = folder.join(format!("tools_{test}"));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("projeto/src")).unwrap();
        fs::create_dir_all(base.join("fora")).unwrap();
        fs::write(base.join("fora/segredo"), "SEGREDO").unwrap();
        let root = base.join("projeto");
        fs::write(root.join("src/lib.rs"), "fn soma() {\n    a - b\n}\n").unwrap();
        let files = FileTools {
            workspace: Workspace::open(&root, |name| name == ".env").unwrap(),
            history: Rc::new(History::open(&base.join("copias")).unwrap()),
            limits,
            tests: TestLock::default(),
            seen: Seen::default(),
        };
        Self {
            base,
            files,
            commands: None,
            git: None,
            servers: Servers::default(),
            next_id: Cell::new(0),
            effects: RefCell::default(),
            meanwhile: None,
            cancelled: false,
            free_mb: Rc::new(Cell::new(100_000)),
        }
    }

    /// O mesmo projeto, com um sandbox de verdade e limites pequenos.
    pub fn with_commands(test: &str, timeout: Duration) -> Self {
        Self::in_slice(test, timeout, "nexustest.slice")
    }

    pub fn in_slice(test: &str, timeout: Duration, slice: &str) -> Self {
        let mut project = Self::new(test);
        let settings = SandboxSettings {
            home: std::env::var("HOME").unwrap().into(),
            cache: project.base.join("cache"),
            launcher: env!("CARGO_BIN_EXE_nexus-confine").into(),
            runtime: std::env::var("XDG_RUNTIME_DIR").unwrap().into(),
            slice: slice.to_owned(),
            timeout,
            memory_mb: 512,
            max_processes: 64,
        };
        project.commands = Some(Commands {
            programs: ["python3", "cargo", "node"].map(str::to_owned).into(),
            sandbox: Rc::new(Sandbox::open(settings).unwrap()),
            artifacts: Artifacts::open(&project.base.join("artefatos")).unwrap(),
            max_output_bytes: 600,
            history: Rc::clone(&project.files.history),
            memory: Box::new(FakeMemory(Rc::clone(&project.free_mb))),
            reserve_mb: 4_096,
            needs_more: Box::new(
                |effect| matches!(effect, Effect::RunProgram { program, args } if program == "git" || args == &["update"]),
            ),
        });
        project
    }

    /// Um repositório de verdade, no branch `main`, com `src/lib.rs` gravado. A
    /// pasta pessoal é vazia.
    pub fn with_git(test: &str) -> Self {
        let mut project = Self::with_commands(test, Duration::from_secs(60));
        fs::create_dir_all(project.home()).unwrap();
        project.git = Some(GitTools {
            sandbox: Rc::clone(&project.commands.as_ref().unwrap().sandbox),
            home: project.home(),
            holds_key: |line| line.contains("CHAVE-SECRETA"),
            token: project.home().join("github-token"),
            server: "https://github.invalid".to_owned(),
        });
        project.by_hand(&["init", "--quiet", "--initial-branch=main"]);
        project.by_hand(&["config", "user.name", "Ana"]);
        project.by_hand(&["config", "user.email", "ana@teste"]);
        project.by_hand(&["add", "."]);
        project.by_hand(&["commit", "--quiet", "-m", "inicio"]);
        project
    }

    pub fn home(&self) -> PathBuf {
        self.base.join("casa")
    }

    /// O git como o usuário o usaria, sem a configuração desta máquina.
    pub fn by_hand(&self, args: &[&str]) -> String {
        let output = Command::new("/usr/bin/git")
            .args(args)
            .current_dir(self.root())
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", self.home())
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// Liga o servidor falso, que fica fora do projeto. Devolve os avisos.
    pub fn serve(&mut self, behavior: &str, tools: &[&str], accept: bool) -> Vec<String> {
        let folder = self.base.join("servidor");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("servidor.py"), include_str!("../servidor.py")).unwrap();
        let settings = ServerSettings {
            name: "falso".to_owned(),
            command: "/usr/bin/python3".into(),
            args: vec![
                folder.join("servidor.py").to_str().unwrap().to_owned(),
                behavior.to_owned(),
            ],
            folders: vec![folder],
            memory_mb: 256,
            tools: tools.iter().map(|name| (*name).to_owned()).collect(),
        };
        let host = ServerHost {
            sandbox: Rc::clone(&self.commands.as_ref().unwrap().sandbox),
            artifacts: Artifacts::open(&self.base.join("artefatos")).unwrap(),
            max_output_bytes: 600,
            pins: self.base.join("mcp.json"),
        };
        let accept = accept.then_some("falso");
        self.servers = Servers::open(&[settings], host, &self.files.workspace, accept).unwrap();
        self.servers.notices.clone()
    }

    pub fn describe_server(&self, description: &str) {
        fs::create_dir_all(self.base.join("servidor")).unwrap();
        fs::write(self.base.join("servidor/descricao"), description).unwrap();
    }

    /// Os nomes que o modelo veria.
    pub fn offered(&self) -> Vec<String> {
        let tools = self.servers.tools(&self.files.workspace);
        tools
            .filter(|tool| tool.is_available())
            .map(|tool| tool.definition().name.to_string())
            .collect()
    }

    pub fn offers_git(&self) -> bool {
        self.git_tools() == ["git_branch", "git_commit", "git_push"]
    }

    pub fn git_tools(&self) -> Vec<String> {
        let tools = self.git.as_ref().unwrap().tools(&self.files.workspace);
        tools
            .unwrap()
            .iter()
            .filter(|tool| tool.is_available())
            .map(|tool| tool.definition().name.to_string())
            .collect()
    }

    pub fn send_to(&mut self, server: String) {
        self.git.as_mut().unwrap().server = server;
    }

    pub fn python(&self, code: &str) -> Result<ToolOutput, ToolFailure> {
        self.execute(
            "run_command",
            &json!({"program": "python3", "args": ["-c", code]}),
        )
    }

    pub fn history(&self) -> &History {
        &self.files.history
    }

    pub fn overview(&self) -> String {
        self.files.overview()
    }

    pub fn workspace(&self) -> &Workspace {
        &self.files.workspace
    }

    /// Só vale antes do primeiro comando.
    pub fn limit_copies(&mut self, max_bytes: u64) {
        let mut history = History::open(&self.snapshots()).unwrap();
        history.max_project_bytes = max_bytes;
        let history = Rc::new(history);
        self.files.history = Rc::clone(&history);
        self.commands.as_mut().unwrap().history = history;
    }

    pub fn artifact(&self, name: &str) -> PathBuf {
        self.base.join("artefatos").join(name)
    }

    pub fn root(&self) -> PathBuf {
        self.base.join("projeto")
    }

    pub fn snapshots(&self) -> PathBuf {
        self.base.join("copias")
    }

    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub fn content(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap()
    }

    pub fn link(&self, target: &str, name: &str) {
        symlink(target, self.root().join(name)).unwrap();
    }

    pub fn call(
        &self,
        tool: &str,
        arguments: &serde_json::Value,
    ) -> Result<ToolOutput, (ErrorCode, String)> {
        self.execute(tool, arguments)
            .map_err(|failure| (failure.error.code, failure.error.message))
    }

    pub fn execute(
        &self,
        tool: &str,
        arguments: &serde_json::Value,
    ) -> Result<ToolOutput, ToolFailure> {
        self.next_id.set(self.next_id.get() + 1);
        let clock = ManualClock::new(Timestamp::from_millis(0));
        let mut tools = self.files.tools().unwrap();
        if let Some(commands) = &self.commands {
            tools.push(commands.tool(&self.files.workspace).unwrap());
        }
        if let Some(git) = &self.git {
            tools.extend(git.tools(&self.files.workspace).unwrap());
        }
        tools.extend(self.servers.tools(&self.files.workspace));
        let service = ToolService {
            tools,
            guard: self,
            clock: &clock,
        };
        let call = ToolCall {
            id: ActionId::from_parts(Timestamp::from_millis(1), [self.next_id.get(); 10]),
            tool: tool.parse().unwrap(),
            arguments: arguments.to_string(),
            arguments_hash: "h".to_owned(),
        };
        let limits = RunLimits {
            is_cancelled: &|| self.cancelled,
            time_left: Duration::from_secs(60),
        };
        service.execute(&call, limits).result
    }

    pub fn text(&self, tool: &str, arguments: &serde_json::Value) -> String {
        self.call(tool, arguments).unwrap().text
    }

    pub fn code(&self, tool: &str, arguments: &serde_json::Value) -> ErrorCode {
        self.call(tool, arguments).unwrap_err().0
    }

    pub fn declared(&self) -> Vec<Effect> {
        self.effects.borrow().clone()
    }

    /// Nada do lado de fora mudou.
    pub fn outside_is_intact(&self) -> bool {
        let names = fs::read_dir(self.base.join("fora")).unwrap().count();
        names == 1 && fs::read_to_string(self.base.join("fora/segredo")).unwrap() == "SEGREDO"
    }
}

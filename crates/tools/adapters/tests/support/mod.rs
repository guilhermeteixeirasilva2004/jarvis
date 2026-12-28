use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jarvis_kernel::{ActionId, Effect, ErrorCode, ManualClock, Timestamp};
use jarvis_tools_adapters::{FileLimits, FileTools, Snapshots, Workspace};
use jarvis_tools_core::{
    ActionRequest, AuditUnavailable, Authorization, Decision, PolicyGuard, RunLimits, ToolCall,
    ToolOutput, ToolService,
};

/// Um projeto em disco, com uma pasta de fora que ninguém pode alcançar. A
/// política falsa aceita tudo: aqui se testa o que as ferramentas seguram
/// sozinhas.
pub struct Project {
    base: PathBuf,
    files: FileTools,
    next_id: Cell<u8>,
    effects: RefCell<Vec<Effect>>,
    /// Executado depois da autorização e antes da ação.
    pub meanwhile: Option<fn(&Path)>,
    pub cancelled: bool,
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
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("projeto/src")).unwrap();
        fs::create_dir_all(base.join("fora")).unwrap();
        fs::write(base.join("fora/segredo"), "SEGREDO").unwrap();
        let root = base.join("projeto");
        fs::write(root.join("src/lib.rs"), "fn soma() {\n    a - b\n}\n").unwrap();
        let files = FileTools {
            workspace: Workspace::open(&root, |name| name == ".env").unwrap(),
            snapshots: Snapshots::open(&base.join("copias")).unwrap(),
            limits,
        };
        Self {
            base,
            files,
            next_id: Cell::new(0),
            effects: RefCell::default(),
            meanwhile: None,
            cancelled: false,
        }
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
        self.next_id.set(self.next_id.get() + 1);
        let clock = ManualClock::new(Timestamp::from_millis(0));
        let service = ToolService {
            tools: self.files.tools().unwrap(),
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
            time_left: Duration::from_secs(1),
        };
        service
            .execute(&call, limits)
            .result
            .map_err(|failure| (failure.error.code, failure.error.message))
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

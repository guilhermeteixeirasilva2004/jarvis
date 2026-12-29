use std::cell::RefCell;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use nexus_agent_adapters::{Live, SqliteSessionStore};
use nexus_agent_core::{
    CallLimits, ModelError, ModelGateway, ModelOutput, ModelReply, ModelRequest, Usage,
};
use nexus_app::chat::Chat;
use nexus_app::config::Config;
use nexus_app::desktop::{Link, Service, socket_path};
use nexus_app::paths::Paths;
use nexus_app::{Interrupts, SystemClock, View, database};
use nexus_policy_adapters::SqliteAuditLog;
use serde_json::{Value, json};

/// O modelo só volta quando a tarefa é cancelada.
pub const HANG: &str = "espera";

struct FakeModel<'a> {
    replies: RefCell<Vec<&'static str>>,
    link: &'a Link,
}

impl ModelGateway for FakeModel<'_> {
    fn complete(
        &self,
        _: ModelRequest<'_>,
        limits: CallLimits<'_>,
    ) -> Result<ModelReply, ModelError> {
        self.link.live(&Live::Started);
        let output = match self.replies.borrow_mut().pop() {
            Some(HANG) => {
                let started = Instant::now();
                while !limits.cancel.is_cancelled() {
                    assert!(started.elapsed() < Duration::from_secs(20), "não cancelou");
                    thread::yield_now();
                }
                return Err(ModelError::Cancelled);
            }
            Some(text) if !text.starts_with('{') => ModelOutput::Text(text.to_owned()),
            Some(call) => ModelOutput::ToolCall {
                json: call.to_owned(),
            },
            None => ModelOutput::Text("fim\u{202e}".to_owned()),
        };
        Ok(ModelReply {
            output,
            usage: Usage::default(),
        })
    }
}

pub struct Window(pub BufReader<UnixStream>);

impl Window {
    pub fn connect(socket: &Path) -> Self {
        let started = Instant::now();
        loop {
            if let Ok(stream) = UnixStream::connect(socket) {
                let timeout = Some(Duration::from_secs(20));
                stream.set_read_timeout(timeout).unwrap();
                return Self(BufReader::new(stream));
            }
            assert!(started.elapsed() < Duration::from_secs(20), "não abriu");
            thread::yield_now();
        }
    }

    pub fn send(&mut self, message: &Value) {
        writeln!(self.0.get_mut(), "{message}").unwrap();
    }

    pub fn read(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or(Value::Null)
    }

    /// Lê até chegar uma mensagem deste tipo.
    pub fn until(&mut self, kind: &str) -> Value {
        loop {
            let event = self.read();
            assert_ne!(event, Value::Null, "fechou antes de {kind}");
            if event["type"] == kind {
                return event;
            }
            assert_ne!(event["type"], "error", "{event}");
        }
    }

    pub fn open(socket: &Path, project: &Path) -> Self {
        let mut window = Self::connect(socket);
        assert_eq!(window.until("hello")["version"], 1);
        window.send(&json!({"type": "open", "project": project}));
        window.until("ready");
        window
    }
}

/// Liga o serviço, roda a janela em outra thread e pede para encerrar.
pub fn with_window(test: &str, replies: &[&'static str], window: impl FnOnce(&Path, &Path) + Send) {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("desktop_{test}"));
    let _ = fs::remove_dir_all(&base);
    let project = base.join("projeto");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("a.txt"), "um").unwrap();
    // O caminho de um soquete tem no máximo 107 bytes.
    let runtime = std::env::temp_dir().join(format!("nexus-{test}-{}", std::process::id()));
    let mut paths = Paths::new(base.join("casa"), runtime.clone());
    fs::create_dir_all(&paths.home).unwrap();
    paths.launcher = env!("CARGO_BIN_EXE_nexusd").into();
    // O sandbox fala com o systemd do usuário; o soquete fica à parte.
    paths.runtime = std::env::var("XDG_RUNTIME_DIR").unwrap().into();
    let config = Config::parse(&format!(
        "[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{}\"\n",
        "a".repeat(64)
    ))
    .unwrap();
    let audit = SqliteAuditLog::open(&paths.audit).unwrap();
    database::prepare(&paths.database).unwrap();
    let store = SqliteSessionStore::open(&paths.database, config.model_name()).unwrap();
    let clock = SystemClock::new();
    let link = Link::default();
    let interrupts = Interrupts::default();
    let model = FakeModel {
        replies: RefCell::new(replies.iter().rev().copied().collect()),
        link: &link,
    };
    let socket: PathBuf = socket_path(&runtime).unwrap();
    let service = Service {
        chat: Chat {
            paths: &paths,
            config: &config,
            clock: &clock,
            audit: &audit,
            store: &store,
            model: &model,
            view: &link,
        },
        link: &link,
        interrupts: &interrupts,
    };
    thread::scope(|scope| {
        let window = scope.spawn(|| {
            /// Encerra o serviço mesmo se a janela falhar no meio.
            struct Leave(Interrupts);
            impl Drop for Leave {
                fn drop(&mut self) {
                    while !self.0.is_leaving() {
                        self.0.press();
                    }
                }
            }
            let _leave = Leave(interrupts.clone());
            window(&socket, &project);
        });
        service.run(&socket).unwrap();
        window.join().unwrap();
    });
    assert!(!socket.exists(), "o soquete some no fim");
    fs::remove_dir_all(runtime).unwrap();
}

/// O git do usuário, preparando o projeto.
pub fn git(project: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .args(args)
        .current_dir(project)
        .env_clear()
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

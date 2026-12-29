//! Ferramentas de programas externos, pelo MCP: `PROJETO.md`, seção 14.5. Nada do
//! que o servidor diz é ordem: ele só oferece o que o usuário listou, e a política
//! decide cada chamada como a de qualquer outra ferramenta.

mod pins;
mod schema;
mod session;
mod wire;

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use nexus_kernel::{Effect, ErrorCode, ToolError, ToolName, ToolNameError};
use nexus_tools_core::{
    Authorized, CommandBudget, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput,
};
use serde_json::Value;

use crate::commands::present;
use crate::protect::Hidden;
use crate::sandbox::Launch;
use crate::workspace::refuse;
use crate::{Artifacts, Sandbox, Workspace};
use pins::{Pins, fingerprint};
use session::{Failure, Session};
use wire::{Broken, Wait, Wire};

const START_TIME: Duration = Duration::from_secs(15);
/// Depois disso, o servidor não é mais religado nesta conversa.
const MAX_FAILURES: u32 = 3;
const MAX_DESCRIPTION: usize = 200;
const MAX_SCHEMA_BYTES: usize = 4_096;

/// Um servidor, como o usuário o configurou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    /// Letras minúsculas e números.
    pub name: String,
    /// Caminho absoluto do programa.
    pub command: PathBuf,
    pub args: Vec<String>,
    /// Pastas de fora do projeto que ele pode ler.
    pub folders: Vec<PathBuf>,
    pub memory_mb: u32,
    /// As únicas ferramentas que ele pode oferecer, pelo nome que têm nele.
    pub tools: Vec<String>,
}

/// O nome que o modelo vê. Assim, nenhuma imita uma ferramenta própria.
pub fn server_tool_name(server: &str, tool: &str) -> Result<ToolName, ToolNameError> {
    let tool = tool.to_ascii_lowercase().replace(['-', '.', '/'], "_");
    format!("mcp__{server}__{tool}").parse()
}

/// O que todos os servidores compartilham.
pub struct ServerHost {
    pub sandbox: Rc<Sandbox>,
    pub artifacts: Artifacts,
    pub max_output_bytes: usize,
    /// Onde ficam as impressões digitais das ferramentas aceitas.
    pub pins: PathBuf,
}

struct Offered {
    name: String,
    definition: ToolDefinition,
    schema: Value,
    fingerprint: String,
}

struct Live {
    session: Session,
    hidden: Hidden,
}

struct Server {
    settings: ServerSettings,
    host: Rc<ServerHost>,
    live: RefCell<Option<Live>>,
    failures: Cell<u32>,
    tools: Vec<Offered>,
}

/// Os servidores ligados para um projeto.
#[derive(Default)]
pub struct Servers {
    all: Vec<Server>,
    /// O que o usuário precisa saber: ferramenta nova, trocada ou que falta.
    pub notices: Vec<String>,
}

fn explain(broken: Broken) -> &'static str {
    match broken {
        Broken::Closed => "ele fechou",
        Broken::TimedOut => "ele demorou demais",
        Broken::Cancelled => "cancelado",
        Broken::Invalid => "ele respondeu algo que não é MCP",
    }
}

fn explain_failure(failure: &Failure, last_error: &str) -> String {
    let mut text = match failure {
        Failure::Broken(broken) => explain(*broken).to_owned(),
        Failure::Refused(why) => format!("ele recusou: {}", schema::plain(why, 200)),
    };
    if !last_error.is_empty() {
        text.push_str(&format!(" ({})", schema::plain(last_error, 200)));
    }
    text
}

fn offer(server: &str, name: &str, tool: &Value) -> Result<Offered, String> {
    let schema = tool
        .get("inputSchema")
        .and_then(schema::simplify)
        .filter(|schema| schema.to_string().len() <= MAX_SCHEMA_BYTES)
        .ok_or("o formato dos argumentos não é aceito")?;
    let description = tool.get("description").and_then(Value::as_str);
    let description = format!(
        "External tool, from {server}: {}",
        description.unwrap_or("no description")
    );
    Ok(Offered {
        name: name.to_owned(),
        definition: ToolDefinition {
            name: server_tool_name(server, name).map_err(|error| error.to_string())?,
            description: schema::plain(&description, MAX_DESCRIPTION),
            input_schema: schema.to_string(),
        },
        schema,
        fingerprint: fingerprint(tool),
    })
}

fn named<'a>(tools: &'a [Value], name: &str) -> Option<&'a Value> {
    tools
        .iter()
        .find(|tool| tool.get("name").and_then(Value::as_str) == Some(name))
}

impl Servers {
    /// Liga cada servidor. Um que não funciona vira um aviso, e o Nexus segue sem
    /// ele. `accept` é o servidor cujas mudanças o usuário acabou de aceitar.
    pub fn open(
        settings: &[ServerSettings],
        host: ServerHost,
        workspace: &Workspace,
        accept: Option<&str>,
    ) -> io::Result<Self> {
        let mut servers = Self::default();
        if settings.is_empty() {
            return Ok(servers);
        }
        let mut pins = Pins::open(&host.pins)?;
        let host = Rc::new(host);
        for settings in settings {
            let mut server = Server {
                settings: settings.clone(),
                host: Rc::clone(&host),
                live: RefCell::default(),
                failures: Cell::default(),
                tools: Vec::new(),
            };
            let name = &settings.name;
            let wait = Wait {
                deadline: Instant::now() + START_TIME,
                is_cancelled: &|| false,
            };
            match server.connect(workspace, wait) {
                Ok((live, found)) => {
                    let accepted = accept == Some(name);
                    servers.choose(&mut server, &found, &mut pins, accepted);
                    server.live = RefCell::new(Some(live));
                }
                Err(why) => {
                    tracing::warn!(server = name, why, "external server did not start");
                    let notice = format!("O servidor externo {name} não ligou: {why}.");
                    servers.notices.push(notice);
                }
            }
            if !server.tools.is_empty() {
                servers.all.push(server);
            }
        }
        pins.save()?;
        Ok(servers)
    }

    /// Fica só com o que o usuário listou e que não mudou desde que ele aceitou.
    fn choose(&mut self, server: &mut Server, found: &[Value], pins: &mut Pins, accepted: bool) {
        let from = &server.settings.name;
        for name in &server.settings.tools {
            let key = format!("{from}/{name}");
            let Some(tool) = named(found, name) else {
                self.notices.push(format!(
                    "O servidor externo {from} não tem a ferramenta {name}."
                ));
                continue;
            };
            let offered = match offer(from, name, tool) {
                Ok(offered) => offered,
                Err(why) => {
                    self.notices
                        .push(format!("Ferramenta externa {key} bloqueada: {why}."));
                    continue;
                }
            };
            match pins.get(&key) {
                Some(known) if known == offered.fingerprint => {}
                Some(_) if !accepted => {
                    self.notices.push(format!(
                        "Ferramenta externa {key} bloqueada: a descrição ou o formato dela mudou. \
                         Para ver e aceitar: nexusd mcp aceitar {from}"
                    ));
                    continue;
                }
                Some(_) => pins.set(&key, &offered.fingerprint),
                None => {
                    self.notices
                        .push(format!("Ferramenta externa nova: {key}."));
                    pins.set(&key, &offered.fingerprint);
                }
            }
            server.tools.push(offered);
        }
    }

    /// Quantos estão ligados.
    #[must_use]
    pub fn len(&self) -> usize {
        self.all.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn tools<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> impl Iterator<Item = Box<dyn Tool + 'a>> {
        self.all.iter().flat_map(move |server| {
            server.tools.iter().map(move |offered| {
                Box::new(ServerTool {
                    server,
                    offered,
                    workspace,
                }) as Box<dyn Tool>
            })
        })
    }

    /// Nome e descrição de cada ferramenta ligada, para o usuário conferir.
    pub fn describe(&self) -> impl Iterator<Item = (&ToolName, &str)> {
        self.all
            .iter()
            .flat_map(|server| &server.tools)
            .map(|tool| {
                let definition = &tool.definition;
                (&definition.name, definition.description.as_str())
            })
    }
}

impl Server {
    /// Liga o servidor e pergunta o que ele tem.
    fn connect(&self, workspace: &Workspace, wait: Wait<'_>) -> Result<(Live, Vec<Value>), String> {
        let protected = workspace
            .protected()
            .map_err(|error| schema::plain(&error.message, 200))?;
        let hidden = protected.hidden(workspace);
        let mut extra = self.settings.folders.clone();
        if !self.settings.command.starts_with("/usr") {
            extra.push(self.settings.command.clone());
        }
        let program = self.settings.command.to_str().ok_or("caminho inválido")?;
        let child = self
            .host
            .sandbox
            .start(Launch {
                root: Path::new(workspace.root()),
                protected: &protected,
                program,
                args: &self.settings.args,
                downloads: false,
                read_only: true,
                extra: &extra,
                budget: CommandBudget {
                    memory_mb: self.settings.memory_mb,
                    jobs: 1,
                },
                git: None,
            })
            .map_err(|error| error.to_string())?;
        let wire = Wire::new(child).ok_or("sem as saídas dele")?;
        let mut session = Session::open(wire, wait)
            .map_err(|(failure, last_error)| explain_failure(&failure, &last_error))?;
        let tools = session
            .tools(wait)
            .map_err(|failure| explain_failure(&failure, ""))?;
        Ok((Live { session, hidden }, tools))
    }

    /// Se ele caiu, ou se o que precisa ficar escondido no projeto mudou, liga de
    /// novo e confere se oferece as mesmas ferramentas.
    fn revive(&self, workspace: &Workspace, wait: Wait<'_>) -> Result<Live, ToolError> {
        let stopped = || refuse(ErrorCode::Unavailable, "the external server stopped");
        if let Some(live) = self.live.take() {
            let same = workspace
                .protected()
                .is_ok_and(|now| now.hidden(workspace) == live.hidden);
            if same && !live.session.is_closed() {
                return Ok(live);
            }
        }
        if self.failures.get() >= MAX_FAILURES {
            return Err(stopped());
        }
        let (live, found) = self.connect(workspace, wait).map_err(|why| {
            if !(wait.is_cancelled)() {
                self.failures.set(self.failures.get() + 1);
            }
            tracing::warn!(
                server = self.settings.name,
                why,
                "external server did not restart"
            );
            stopped()
        })?;
        let unchanged = self.tools.iter().all(|tool| {
            named(&found, &tool.name).is_some_and(|now| fingerprint(now) == tool.fingerprint)
        });
        if !unchanged {
            self.failures.set(MAX_FAILURES);
            tracing::warn!(
                server = self.settings.name,
                "external server changed its tools"
            );
            return Err(refuse(
                ErrorCode::Unavailable,
                "the external server changed its tools, so it was blocked",
            ));
        }
        Ok(live)
    }

    fn call(
        &self,
        tool: &str,
        arguments: &Value,
        workspace: &Workspace,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let time = limits.time_left.min(self.host.sandbox.settings().timeout);
        let wait = Wait {
            deadline: Instant::now() + time,
            is_cancelled: limits.is_cancelled,
        };
        // Religar tem o seu próprio tempo.
        let start = Wait {
            deadline: Instant::now() + limits.time_left.min(START_TIME),
            ..wait
        };
        let mut live = self.revive(workspace, start)?;
        let wait = Wait {
            deadline: Instant::now() + time,
            ..wait
        };
        let broken = match live.session.call(tool, arguments, wait) {
            Ok(answer) => {
                self.live.replace(Some(live));
                let output = present(
                    answer.text.as_bytes(),
                    &self.host.artifacts,
                    self.host.max_output_bytes,
                );
                return if answer.is_error {
                    let error = refuse(ErrorCode::CommandFailed, "the external tool failed");
                    Err(ToolFailure { error, output })
                } else {
                    Ok(output)
                };
            }
            Err(Failure::Refused(why)) => {
                self.live.replace(Some(live));
                let why = format!("the external server refused: {}", schema::plain(&why, 200));
                return Err(refuse(ErrorCode::CommandFailed, why).into());
            }
            Err(Failure::Broken(broken)) => broken,
        };
        // Sem saber em que ponto ele parou, só religando.
        drop(live);
        if broken != Broken::Cancelled {
            self.failures.set(self.failures.get() + 1);
        }
        tracing::warn!(
            server = self.settings.name,
            ?broken,
            "external server failed"
        );
        let (code, message) = match broken {
            Broken::Cancelled => (ErrorCode::Unavailable, "cancelled".to_owned()),
            Broken::TimedOut => (
                ErrorCode::Timeout,
                format!(
                    "the external tool did not answer in {} seconds",
                    time.as_secs()
                ),
            ),
            Broken::Closed => (
                ErrorCode::Unavailable,
                "the external server stopped".to_owned(),
            ),
            Broken::Invalid => (
                ErrorCode::Unavailable,
                "the external server sent an invalid or too large answer".to_owned(),
            ),
        };
        Err(refuse(code, message).into())
    }
}

struct ServerTool<'a> {
    server: &'a Server,
    offered: &'a Offered,
    workspace: &'a Workspace,
}

fn parse(arguments: &str) -> Result<Value, ToolError> {
    serde_json::from_str(arguments)
        .map_err(|error| refuse(ErrorCode::InvalidArguments, error.to_string()))
}

impl Tool for ServerTool<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.offered.definition
    }

    fn is_available(&self) -> bool {
        self.server.failures.get() < MAX_FAILURES
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        if let Some(problem) = schema::problem(&self.offered.schema, &parse(arguments)?) {
            return Err(refuse(ErrorCode::InvalidArguments, problem));
        }
        Ok(vec![Effect::CallServer {
            server: self.server.settings.name.clone(),
            tool: self.offered.name.clone(),
        }])
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let arguments = parse(action.arguments())?;
        self.server
            .call(&self.offered.name, &arguments, self.workspace, limits)
    }
}

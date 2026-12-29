//! Ferramentas e regras para uma pasta de projeto.

use std::io;
use std::path::Path;
use std::rc::Rc;

use nexus_kernel::{Effect, Risk, ToolNameError};
use nexus_memory_core::holds_key;
use nexus_policy_core::{Rules, mentions_secret};
use nexus_tools_adapters::{
    Artifacts, Commands, FileLimits, FileTools, GITHUB, GitTools, History, Sandbox, SandboxError,
    SandboxSettings, Seen, ServerHost, ServerSettings, Servers, SystemMemory, TestLock, Workspace,
};
use nexus_tools_core::Tool;

use crate::config::Config;
use crate::memory::SLICE;
use crate::paths::Paths;

pub struct Project {
    pub files: FileTools,
    pub rules: Rules,
    /// Sem sandbox, o Nexus continua, mas não executa nenhum programa.
    pub commands: Result<Commands, SandboxError>,
    /// Branch e commit, também no sandbox.
    pub git: Option<GitTools>,
    /// Programas externos ligados para este projeto.
    pub servers: Servers,
}

impl Project {
    /// As ferramentas e a política recebem a mesma pasta, já canônica.
    pub fn open(root: &Path, paths: &Paths, config: &Config) -> io::Result<Self> {
        Self::accepting(root, paths, config, None)
    }

    /// Como [`Self::open`], aceitando o que mudou nas ferramentas de um servidor.
    pub fn accepting(
        root: &Path,
        paths: &Paths,
        config: &Config,
        server: Option<&str>,
    ) -> io::Result<Self> {
        let workspace = Workspace::open(root, mentions_secret)?;
        let home = paths.home.canonicalize()?;
        if home.starts_with(workspace.root()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a pasta pessoal não pode ser o projeto",
            ));
        }
        let history = Rc::new(History::open(&paths.snapshots)?);
        let files = FileTools {
            workspace,
            history: Rc::clone(&history),
            limits: FileLimits {
                max_output_bytes: config.max_tool_output_bytes,
                ..FileLimits::default()
            },
            tests: TestLock::default(),
            seen: Seen::default(),
        };
        let rules = Rules {
            workspace: files.workspace.root().to_owned(),
            home: home
                .to_str()
                .ok_or(io::ErrorKind::InvalidFilename)?
                .to_owned(),
            allowed_programs: config.policy.allowed_programs.clone(),
            server_tools: config.servers.risks.clone(),
        };
        let commands = commands(paths, config, rules.clone(), history)
            .inspect_err(|error| tracing::error!(%error, "commands are disabled"));
        // Sem sandbox, nenhum programa externo roda.
        let servers = match &commands {
            Ok(commands) => servers(paths, config, &rules, commands, &files.workspace, server)?,
            Err(_) => Servers::default(),
        };
        let git = commands.as_ref().ok().map(|commands| GitTools {
            sandbox: Rc::clone(&commands.sandbox),
            home: paths.home.clone(),
            holds_key,
            token: paths.github_token.clone(),
            server: GITHUB.to_owned(),
        });
        Ok(Self {
            files,
            rules,
            git,
            commands,
            servers,
        })
    }

    pub fn tools(&self) -> Result<Vec<Box<dyn Tool + '_>>, ToolNameError> {
        let mut tools = self.files.tools()?;
        if let Ok(commands) = &self.commands {
            tools.push(commands.tool(&self.files.workspace)?);
        }
        if let Some(git) = &self.git {
            tools.extend(git.tools(&self.files.workspace)?);
        }
        tools.extend(self.servers.tools(&self.files.workspace));
        Ok(tools)
    }
}

/// As pastas que o usuário liberou não podem alcançar segredos nem os dados do
/// Nexus: o servidor leria tudo sem passar pela política.
fn is_reachable(rules: &Rules, settings: &ServerSettings) -> bool {
    settings
        .folders
        .iter()
        .chain([&settings.command])
        .all(|path| {
            let Some(real) = path.canonicalize().ok() else {
                return false;
            };
            [path, &real].into_iter().all(|path| {
                path.to_str().is_some_and(|path| {
                    // Escrever, porque também recusa uma pasta que contém a do Nexus.
                    rules.classify(&[Effect::WritePath(path.to_owned())]) != Risk::R5
                })
            })
        })
}

fn servers(
    paths: &Paths,
    config: &Config,
    rules: &Rules,
    commands: &Commands,
    workspace: &Workspace,
    accept: Option<&str>,
) -> io::Result<Servers> {
    let (allowed, refused): (Vec<_>, Vec<_>) = config
        .servers
        .all
        .iter()
        .cloned()
        .partition(|settings| is_reachable(rules, settings));
    let host = ServerHost {
        sandbox: Rc::clone(&commands.sandbox),
        artifacts: Artifacts::open(&paths.artifacts)?,
        max_output_bytes: config.max_tool_output_bytes,
        pins: paths.server_pins.clone(),
    };
    // Sem saber o que foi aceito, nenhum liga; o Nexus segue sem eles.
    let mut servers = Servers::open(&allowed, host, workspace, accept).unwrap_or_else(|error| {
        tracing::error!(%error, "external servers are disabled");
        let mut none = Servers::default();
        none.notices.push(format!(
            "Nenhum servidor externo ligou: não consegui usar {}: {error}.",
            paths.server_pins.display()
        ));
        none
    });
    for settings in refused {
        servers.notices.push(format!(
            "O servidor externo {} não ligou: o programa ou uma pasta dele não existe, \
             ou alcança segredos ou os dados do Nexus.",
            settings.name
        ));
    }
    metrics::counter!("nexus_mcp_servers_total", "result" => "on")
        .increment(u64::try_from(servers.len()).unwrap_or(u64::MAX));
    metrics::counter!("nexus_mcp_servers_total", "result" => "off").increment(
        u64::try_from(config.servers.all.len().saturating_sub(servers.len())).unwrap_or(u64::MAX),
    );
    Ok(servers)
}

fn commands(
    paths: &Paths,
    config: &Config,
    rules: Rules,
    history: Rc<History>,
) -> Result<Commands, SandboxError> {
    Ok(Commands {
        programs: config.policy.allowed_programs.clone(),
        sandbox: Rc::new(Sandbox::open(SandboxSettings {
            home: paths.home.clone(),
            cache: paths.cache.clone(),
            launcher: paths.launcher.clone(),
            runtime: paths.runtime.clone(),
            slice: SLICE.to_owned(),
            timeout: config.sandbox.timeout,
            memory_mb: config.sandbox.memory_mb,
            max_processes: config.sandbox.max_processes,
        })?),
        artifacts: Artifacts::open(&paths.artifacts)?,
        max_output_bytes: config.max_tool_output_bytes,
        history,
        memory: Box::new(SystemMemory::default()),
        reserve_mb: config.reserve_mb,
        // O que é R5 segue até a política, para a recusa ficar na auditoria.
        needs_more: Box::new(move |effect: &Effect| {
            matches!(
                rules.classify(std::slice::from_ref(effect)),
                Risk::R3 | Risk::R4
            )
        }),
    })
}

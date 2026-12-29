//! Ferramentas e regras para uma pasta de projeto.

use std::io;
use std::path::Path;
use std::rc::Rc;

use jarvis_kernel::{Effect, Risk, ToolNameError};
use jarvis_policy_core::{Rules, mentions_secret};
use jarvis_tools_adapters::{
    Artifacts, Commands, FileLimits, FileTools, History, Sandbox, SandboxError, SandboxSettings,
    Seen, SystemMemory, TestLock, Workspace,
};
use jarvis_tools_core::Tool;

use crate::config::Config;
use crate::memory::SLICE;
use crate::paths::Paths;

pub struct Project {
    pub files: FileTools,
    pub rules: Rules,
    /// Sem sandbox, o Jarvis continua, mas não executa nenhum programa.
    pub commands: Result<Commands, SandboxError>,
}

impl Project {
    /// As ferramentas e a política recebem a mesma pasta, já canônica.
    pub fn open(root: &Path, paths: &Paths, config: &Config) -> io::Result<Self> {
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
        };
        let commands = commands(paths, config, rules.clone(), history)
            .inspect_err(|error| tracing::error!(%error, "commands are disabled"));
        Ok(Self {
            files,
            rules,
            commands,
        })
    }

    pub fn tools(&self) -> Result<Vec<Box<dyn Tool + '_>>, ToolNameError> {
        let mut tools = self.files.tools()?;
        if let Ok(commands) = &self.commands {
            tools.push(commands.tool(&self.files.workspace)?);
        }
        Ok(tools)
    }
}

fn commands(
    paths: &Paths,
    config: &Config,
    rules: Rules,
    history: Rc<History>,
) -> Result<Commands, SandboxError> {
    Ok(Commands {
        programs: config.policy.allowed_programs.clone(),
        sandbox: Sandbox::open(SandboxSettings {
            home: paths.home.clone(),
            cache: paths.cache.clone(),
            launcher: paths.launcher.clone(),
            runtime: paths.runtime.clone(),
            slice: SLICE.to_owned(),
            timeout: config.sandbox.timeout,
            memory_mb: config.sandbox.memory_mb,
            max_processes: config.sandbox.max_processes,
        })?,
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

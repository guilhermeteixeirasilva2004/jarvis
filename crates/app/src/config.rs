//! `~/.config/nexus/config.toml`: `docs/DADOS.md`, seção 5.
//!
//! Só existem aqui as opções que o código já usa. As demais entram junto com o
//! módulo delas, para nenhuma opção ser aceita e ignorada em silêncio.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nexus_agent_adapters::{LlamaSettings, Retry};
use nexus_agent_core::{ContextBudget, Limits};
use nexus_kernel::Risk;
use nexus_policy_core::is_forbidden_program;
use nexus_telemetry::Level;
use nexus_tools_adapters::{ServerSettings, server_tool_name};
use serde::Deserialize;

const MAX_BYTES: u64 = 64 * 1024;
const WRITABLE_BY_OTHERS: u32 = 0o022;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("não consegui ler {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("{0} pode ser alterado por outro usuário; use chmod go-w e confira o dono")]
    Unsafe(PathBuf),
    #[error("{0} é grande demais para ser uma configuração")]
    TooLarge(PathBuf),
    #[error("configuração inválida: {0}")]
    Syntax(#[from] toml::de::Error),
    #[error("configuração inválida: `{field}` {rule}")]
    Value {
        field: &'static str,
        rule: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub limits: Limits,
    pub budget: ContextBudget,
    pub server: Server,
    pub model: Model,
    pub policy: PolicyConfig,
    pub sandbox: SandboxConfig,
    pub servers: ServersConfig,
    /// RAM que o Nexus inteiro deixa para o resto da máquina.
    pub reserve_mb: u32,
    /// VRAM que o modelo deixa livre, além da que o desktop já usa.
    pub vram_reserve_mb: u32,
    /// Levar ao modelo as tarefas parecidas de outras conversas.
    pub past_tasks: bool,
    pub max_tool_output_bytes: usize,
    pub log_level: Level,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyConfig {
    pub allowed_programs: Vec<String>,
    /// Sem resposta nesse tempo, a ação é recusada.
    pub approval_timeout: Duration,
}

/// Servidores MCP. Nenhum vem ativo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServersConfig {
    pub all: Vec<ServerSettings>,
    /// O nível de cada `servidor/ferramenta`.
    pub risks: BTreeMap<String, Risk>,
}

/// Não há opção para desligar o sandbox nem para dar rede a ele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxConfig {
    pub timeout: Duration,
    pub memory_mb: u32,
    pub max_processes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// Sempre um endereço da própria máquina.
    pub address: SocketAddr,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// Nome do arquivo dentro da pasta de modelos, sem caminho.
    pub file: String,
    pub sha256: String,
    pub temperature: f32,
}

impl Config {
    /// Nome do modelo como aparece nas métricas e nas tarefas salvas.
    #[must_use]
    pub fn model_name(&self) -> String {
        self.model.file.trim_end_matches(".gguf").to_owned()
    }

    #[must_use]
    pub fn llama_settings(&self) -> LlamaSettings {
        LlamaSettings {
            address: self.server.address,
            connect_timeout: self.server.connect_timeout,
            request_timeout: self.server.request_timeout,
            model: self.model_name(),
            temperature: self.model.temperature,
            window_tokens: self.budget.window_tokens,
            retry: Retry::default(),
        }
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let read_error = |source| ConfigError::Read {
            path: path.to_owned(),
            source,
        };
        let owner = fs::metadata("/proc/self").map_err(read_error)?.uid();
        let safe = |metadata: &Metadata| {
            (metadata.uid() == owner || metadata.uid() == 0)
                && metadata.mode() & WRITABLE_BY_OTHERS == 0
        };
        if let Some(dir) = path.parent()
            && !safe(&fs::metadata(dir).map_err(read_error)?)
        {
            return Err(ConfigError::Unsafe(dir.to_owned()));
        }
        // Confere o arquivo já aberto, para ele não ser trocado no intervalo.
        let file = File::open(path).map_err(read_error)?;
        if !safe(&file.metadata().map_err(read_error)?) {
            return Err(ConfigError::Unsafe(path.to_owned()));
        }
        let mut text = String::new();
        let size = file
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(read_error)?;
        if u64::try_from(size).unwrap_or(u64::MAX) > MAX_BYTES {
            return Err(ConfigError::TooLarge(path.to_owned()));
        }
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(text)?;
        raw.validate()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    agent: RawAgent,
    #[serde(default)]
    context: RawContext,
    #[serde(default)]
    memory: RawMemory,
    models: RawModels,
    #[serde(default)]
    policy: RawPolicy,
    #[serde(default)]
    sandbox: RawSandbox,
    #[serde(default)]
    telemetry: RawTelemetry,
    #[serde(default)]
    mcp: BTreeMap<String, RawServer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawAgent {
    max_steps: u32,
    max_minutes: u64,
    max_invalid_outputs: u32,
}

impl Default for RawAgent {
    fn default() -> Self {
        let limits = Limits::default();
        Self {
            max_steps: limits.max_steps,
            max_minutes: limits.max_duration.as_secs() / 60,
            max_invalid_outputs: limits.max_invalid_replies,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawContext {
    window_tokens: u32,
    reserve_output_tokens: u32,
    max_tool_output_bytes: usize,
}

impl Default for RawContext {
    fn default() -> Self {
        let budget = ContextBudget::default();
        Self {
            window_tokens: budget.window_tokens,
            reserve_output_tokens: budget.reserve_output_tokens,
            max_tool_output_bytes: 8_192,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawMemory {
    reserve_mb: u32,
    vram_reserve_mb: u32,
    past_tasks: bool,
}

impl Default for RawMemory {
    fn default() -> Self {
        Self {
            reserve_mb: 4_096,
            vram_reserve_mb: 768,
            past_tasks: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModels {
    #[serde(default = "default_endpoint")]
    endpoint: String,
    #[serde(default = "default_connect_timeout")]
    connect_timeout_ms: u64,
    #[serde(default = "default_request_timeout")]
    request_timeout_ms: u64,
    roles: RawRoles,
}

fn default_endpoint() -> String {
    "http://127.0.0.1:8080".to_owned()
}

const fn default_connect_timeout() -> u64 {
    2_000
}

const fn default_request_timeout() -> u64 {
    300_000
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRoles {
    principal: RawModel,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModel {
    file: String,
    sha256: String,
    #[serde(default = "default_temperature")]
    temperature: f32,
}

const fn default_temperature() -> f32 {
    0.2
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawPolicy {
    allowed_programs: Vec<String>,
    approval_timeout_s: u64,
}

impl Default for RawPolicy {
    fn default() -> Self {
        Self {
            allowed_programs: ["cargo", "rustc", "go", "python3", "node", "git"]
                .map(str::to_owned)
                .to_vec(),
            approval_timeout_s: 300,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawSandbox {
    timeout_s: u64,
    memory_mb: u32,
    max_processes: u32,
}

impl Default for RawSandbox {
    fn default() -> Self {
        Self {
            timeout_s: 120,
            memory_mb: 4_096,
            max_processes: 128,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawTelemetry {
    log_level: String,
}

impl Default for RawTelemetry {
    fn default() -> Self {
        Self {
            log_level: "info".to_owned(),
        }
    }
}

/// Não há opção de rede: o servidor roda no sandbox, como qualquer programa.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServer {
    command: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    folders: Vec<PathBuf>,
    #[serde(default = "default_server_memory")]
    memory_mb: u32,
    tools: RawServerTools,
}

const fn default_server_memory() -> u32 {
    512
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawServerTools {
    /// Só os nomes: todas perguntam antes.
    Names(Vec<String>),
    Levels(BTreeMap<String, String>),
}

fn ensure(valid: bool, field: &'static str, rule: &'static str) -> Result<(), ConfigError> {
    if valid {
        Ok(())
    } else {
        Err(ConfigError::Value { field, rule })
    }
}

impl RawConfig {
    fn validate(self) -> Result<Config, ConfigError> {
        let (agent, context, models) = (self.agent, self.context, self.models);
        let within = |value: u64, min: u64, max: u64| (min..=max).contains(&value);
        ensure(
            within(agent.max_steps.into(), 1, 200),
            "agent.max_steps",
            "deve ficar entre 1 e 200",
        )?;
        ensure(
            within(agent.max_minutes, 1, 240),
            "agent.max_minutes",
            "deve ficar entre 1 e 240",
        )?;
        ensure(
            within(agent.max_invalid_outputs.into(), 1, 10),
            "agent.max_invalid_outputs",
            "deve ficar entre 1 e 10",
        )?;
        ensure(
            within(context.window_tokens.into(), 4_096, 131_072),
            "context.window_tokens",
            "deve ficar entre 4096 e 131072",
        )?;
        ensure(
            context.reserve_output_tokens >= 256
                && context.reserve_output_tokens <= context.window_tokens / 2,
            "context.reserve_output_tokens",
            "deve ficar entre 256 e metade da janela",
        )?;
        ensure(
            (1_024..=65_536).contains(&context.max_tool_output_bytes),
            "context.max_tool_output_bytes",
            "deve ficar entre 1024 e 65536",
        )?;
        ensure(
            (1_024..=65_536).contains(&self.memory.reserve_mb),
            "memory.reserve_mb",
            "deve ficar entre 1024 e 65536",
        )?;
        ensure(
            self.memory.vram_reserve_mb <= 65_536,
            "memory.vram_reserve_mb",
            "deve ficar entre 0 e 65536",
        )?;
        Ok(Config {
            reserve_mb: self.memory.reserve_mb,
            vram_reserve_mb: self.memory.vram_reserve_mb,
            past_tasks: self.memory.past_tasks,
            max_tool_output_bytes: context.max_tool_output_bytes,
            limits: Limits {
                max_steps: agent.max_steps,
                max_duration: Duration::from_secs(agent.max_minutes * 60),
                max_invalid_replies: agent.max_invalid_outputs,
            },
            budget: ContextBudget {
                window_tokens: context.window_tokens,
                reserve_output_tokens: context.reserve_output_tokens,
            },
            server: models.server()?,
            model: models.roles.principal.validate()?,
            policy: self.policy.validate()?,
            sandbox: self.sandbox.validate()?,
            servers: servers(self.mcp)?,
            log_level: self.telemetry.level()?,
        })
    }
}

const MAX_SERVERS: usize = 8;
const MAX_SERVER_TOOLS: usize = 32;

fn servers(raw: BTreeMap<String, RawServer>) -> Result<ServersConfig, ConfigError> {
    ensure(
        raw.len() <= MAX_SERVERS,
        "mcp",
        "tem servidores demais; o máximo é 8",
    )?;
    let mut config = ServersConfig::default();
    for (name, server) in raw {
        let (settings, risks) = server.validate(name)?;
        config.all.push(settings);
        config.risks.extend(risks);
    }
    Ok(config)
}

impl RawServer {
    fn validate(self, name: String) -> Result<(ServerSettings, Vec<(String, Risk)>), ConfigError> {
        ensure(
            (1..=20).contains(&name.len())
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()),
            "mcp",
            "precisa de nomes só com a-z e 0-9, de até 20 letras",
        )?;
        let program = self.command.file_name().and_then(|name| name.to_str());
        ensure(
            self.command.is_absolute() && program.is_some_and(|name| !is_forbidden_program(name)),
            "mcp.command",
            "deve ser o caminho completo de um programa, e não pode ser um proibido, como sudo ou sh",
        )?;
        ensure(
            self.folders.iter().all(|folder| folder.is_absolute()),
            "mcp.folders",
            "deve ter só caminhos completos",
        )?;
        ensure(
            (64..=16_384).contains(&self.memory_mb),
            "mcp.memory_mb",
            "deve ficar entre 64 e 16384",
        )?;
        let levels = match self.tools {
            RawServerTools::Names(names) => {
                names.into_iter().map(|tool| (tool, Risk::R3)).collect()
            }
            RawServerTools::Levels(levels) => levels
                .into_iter()
                .map(|(tool, level)| Ok((tool, risk(&level)?)))
                .collect::<Result<Vec<_>, ConfigError>>()?,
        };
        let names: Result<BTreeSet<_>, _> = levels
            .iter()
            .map(|(tool, _)| server_tool_name(&name, tool))
            .collect();
        ensure(
            (1..=MAX_SERVER_TOOLS).contains(&levels.len())
                && names.is_ok_and(|names| names.len() == levels.len()),
            "mcp.tools",
            "deve ter de 1 a 32 nomes diferentes, só com letras, números, `_`, `-`, `.` e `/`",
        )?;
        let settings = ServerSettings {
            command: self.command,
            args: self.args,
            folders: self.folders,
            memory_mb: self.memory_mb,
            tools: levels.iter().map(|(tool, _)| tool.clone()).collect(),
            name,
        };
        let risks = levels
            .into_iter()
            .map(|(tool, risk)| (format!("{}/{tool}", settings.name), risk))
            .collect();
        Ok((settings, risks))
    }
}

fn risk(level: &str) -> Result<Risk, ConfigError> {
    [Risk::R0, Risk::R1, Risk::R2, Risk::R3, Risk::R4]
        .into_iter()
        .find(|risk| risk.as_str() == level)
        .ok_or(ConfigError::Value {
            field: "mcp.tools",
            rule: "aceita só os níveis R0 a R4",
        })
}

impl RawModels {
    fn server(&self) -> Result<Server, ConfigError> {
        let address = self
            .endpoint
            .strip_prefix("http://")
            .and_then(|address| address.parse::<SocketAddr>().ok())
            .filter(|address| address.ip().is_loopback() && address.port() != 0)
            .ok_or(ConfigError::Value {
                field: "models.endpoint",
                rule: "deve ser um endereço local, como http://127.0.0.1:8080",
            })?;
        for (field, value) in [
            ("models.connect_timeout_ms", self.connect_timeout_ms),
            ("models.request_timeout_ms", self.request_timeout_ms),
        ] {
            ensure(
                (100..=600_000).contains(&value),
                field,
                "deve ficar entre 100 e 600000",
            )?;
        }
        Ok(Server {
            address,
            connect_timeout: Duration::from_millis(self.connect_timeout_ms),
            request_timeout: Duration::from_millis(self.request_timeout_ms),
        })
    }
}

impl RawModel {
    fn validate(self) -> Result<Model, ConfigError> {
        ensure(
            self.file.ends_with(".gguf") && !self.file.contains(['/', '\0']),
            "models.roles.principal.file",
            "deve ser o nome de um arquivo .gguf, sem caminho",
        )?;
        ensure(
            self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
            "models.roles.principal.sha256",
            "deve ter 64 dígitos hexadecimais minúsculos",
        )?;
        ensure(
            (0.0..=2.0).contains(&self.temperature),
            "models.roles.principal.temperature",
            "deve ficar entre 0 e 2",
        )?;
        Ok(Model {
            file: self.file,
            sha256: self.sha256,
            temperature: self.temperature,
        })
    }
}

impl RawPolicy {
    fn validate(self) -> Result<PolicyConfig, ConfigError> {
        let is_name = |name: &String| {
            (1..=64).contains(&name.len())
                && !name.starts_with('-')
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
        };
        ensure(
            self.allowed_programs.iter().all(is_name),
            "policy.allowed_programs",
            "deve ter só nomes de programas, sem caminho",
        )?;
        ensure(
            !self
                .allowed_programs
                .iter()
                .any(|name| is_forbidden_program(name)),
            "policy.allowed_programs",
            "tem um programa que é sempre proibido, como sudo, sh ou docker",
        )?;
        ensure(
            (10..=3_600).contains(&self.approval_timeout_s),
            "policy.approval_timeout_s",
            "deve ficar entre 10 e 3600",
        )?;
        Ok(PolicyConfig {
            allowed_programs: self.allowed_programs,
            approval_timeout: Duration::from_secs(self.approval_timeout_s),
        })
    }
}

impl RawSandbox {
    fn validate(self) -> Result<SandboxConfig, ConfigError> {
        ensure(
            (1..=3_600).contains(&self.timeout_s),
            "sandbox.timeout_s",
            "deve ficar entre 1 e 3600",
        )?;
        ensure(
            (128..=65_536).contains(&self.memory_mb),
            "sandbox.memory_mb",
            "deve ficar entre 128 e 65536",
        )?;
        ensure(
            (16..=4_096).contains(&self.max_processes),
            "sandbox.max_processes",
            "deve ficar entre 16 e 4096",
        )?;
        Ok(SandboxConfig {
            timeout: Duration::from_secs(self.timeout_s),
            memory_mb: self.memory_mb,
            max_processes: self.max_processes,
        })
    }
}

impl RawTelemetry {
    fn level(&self) -> Result<Level, ConfigError> {
        match self.log_level.as_str() {
            "error" => Ok(Level::ERROR),
            "warn" => Ok(Level::WARN),
            "info" => Ok(Level::INFO),
            "debug" => Ok(Level::DEBUG),
            _ => Err(ConfigError::Value {
                field: "telemetry.log_level",
                rule: "deve ser error, warn, info ou debug",
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> String {
        format!(
            "[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{}\"\n",
            "a".repeat(64)
        )
    }

    fn rejected_field(text: &str) -> &'static str {
        match Config::parse(text) {
            Err(ConfigError::Value { field, .. }) => field,
            other => panic!("esperava valor recusado: {other:?}"),
        }
    }

    #[test]
    fn only_the_model_is_required() {
        let config = Config::parse(&minimal()).unwrap();
        assert_eq!(config.limits, Limits::default());
        assert_eq!(config.budget, ContextBudget::default());
        assert_eq!(config.server.address.to_string(), "127.0.0.1:8080");
        assert_eq!(config.policy.approval_timeout, Duration::from_secs(300));
        assert_eq!(config.policy.allowed_programs.len(), 6);
        assert!(matches!(Config::parse(""), Err(ConfigError::Syntax(_))));
    }

    #[test]
    fn unknown_fields_are_rejected_at_every_level() {
        for extra in [
            "[policy]\nenabled = false\n",
            "[sandbox]\nenabled = false\n",
            "[sandbox]\nnetwork = true\n",
            "[agent]\nmax_step = 3\n",
            "[context]\nx = 1\n",
            "[telemetry]\nx = 1\n",
            "[models]\nx = 1\n",
            "[mcp.a]\ncommand = \"/x\"\ntools = [\"x\"]\nnetwork = true\n",
            "[models.roles.pesado]\nfile = \"a.gguf\"\n",
        ] {
            let result = Config::parse(&(minimal() + extra));
            assert!(matches!(result, Err(ConfigError::Syntax(_))), "{extra}");
        }
    }

    #[test]
    fn an_external_tool_asks_first_unless_the_user_gave_it_a_level() {
        let text = minimal()
            + "[mcp.notas]\ncommand = \"/x/notas\"\ntools = [\"ler-tudo\"]\n\
               [mcp.blender]\ncommand = \"/x/b\"\ntools = { render = \"R2\", rodar = \"R4\" }\n";
        let servers = Config::parse(&text).unwrap().servers;
        assert_eq!(servers.all.len(), 2);
        let risks = [
            ("blender/render".to_owned(), Risk::R2),
            ("blender/rodar".to_owned(), Risk::R4),
            ("notas/ler-tudo".to_owned(), Risk::R3),
        ];
        assert_eq!(servers.risks, risks.into());
        assert!(Config::parse(&minimal()).unwrap().servers.all.is_empty());
    }

    #[test]
    fn only_local_endpoints_are_accepted() {
        let with = |endpoint: &str| format!("[models]\nendpoint = \"{endpoint}\"\n{}", minimal());
        for good in ["http://127.0.0.1:9", "http://[::1]:8080"] {
            assert!(Config::parse(&with(good)).is_ok(), "{good}");
        }
        for bad in [
            "http://192.168.0.2:8080",
            "http://0.0.0.0:8080",
            "http://localhost:8080",
            "https://127.0.0.1:8080",
            "http://127.0.0.1:8080@evil.com",
            "http://127.0.0.1:8080/x",
            "http://127.0.0.1",
            "http://127.0.0.1:0",
        ] {
            assert_eq!(rejected_field(&with(bad)), "models.endpoint", "{bad}");
        }
    }

    #[test]
    fn values_out_of_range_are_rejected() {
        for (extra, field) in [
            ("[agent]\nmax_steps = 0\n", "agent.max_steps"),
            ("[agent]\nmax_minutes = 241\n", "agent.max_minutes"),
            (
                "[agent]\nmax_invalid_outputs = 11\n",
                "agent.max_invalid_outputs",
            ),
            ("[context]\nwindow_tokens = 4095\n", "context.window_tokens"),
            (
                "[context]\nreserve_output_tokens = 16385\n",
                "context.reserve_output_tokens",
            ),
            (
                "[context]\nmax_tool_output_bytes = 1023\n",
                "context.max_tool_output_bytes",
            ),
            (
                "[models]\nconnect_timeout_ms = 99\n",
                "models.connect_timeout_ms",
            ),
            (
                "[policy]\napproval_timeout_s = 9\n",
                "policy.approval_timeout_s",
            ),
            (
                "[policy]\nallowed_programs = [\"sudo\"]\n",
                "policy.allowed_programs",
            ),
            (
                "[policy]\nallowed_programs = [\"./cargo\"]\n",
                "policy.allowed_programs",
            ),
            (
                "[policy]\nallowed_programs = [\"\"]\n",
                "policy.allowed_programs",
            ),
            ("[memory]\nreserve_mb = 1023\n", "memory.reserve_mb"),
            (
                "[memory]\nvram_reserve_mb = 65537\n",
                "memory.vram_reserve_mb",
            ),
            (
                "[mcp.a]\ncommand = \"python3\"\ntools = [\"x\"]\n",
                "mcp.command",
            ),
            (
                "[mcp.a]\ncommand = \"/usr/bin/sudo\"\ntools = [\"x\"]\n",
                "mcp.command",
            ),
            ("[mcp.a_b]\ncommand = \"/x\"\ntools = [\"x\"]\n", "mcp"),
            (
                "[mcp.a]\ncommand = \"/x\"\nfolders = [\"x\"]\ntools = [\"x\"]\n",
                "mcp.folders",
            ),
            (
                "[mcp.a]\ncommand = \"/x\"\nmemory_mb = 63\ntools = [\"x\"]\n",
                "mcp.memory_mb",
            ),
            ("[mcp.a]\ncommand = \"/x\"\ntools = []\n", "mcp.tools"),
            (
                "[mcp.a]\ncommand = \"/x\"\ntools = [\"a-b\", \"A_b\"]\n",
                "mcp.tools",
            ),
            (
                "[mcp.a]\ncommand = \"/x\"\ntools = { x = \"R5\" }\n",
                "mcp.tools",
            ),
            ("[sandbox]\ntimeout_s = 0\n", "sandbox.timeout_s"),
            ("[sandbox]\nmemory_mb = 127\n", "sandbox.memory_mb"),
            ("[sandbox]\nmax_processes = 15\n", "sandbox.max_processes"),
            (
                "[telemetry]\nlog_level = \"trace\"\n",
                "telemetry.log_level",
            ),
        ] {
            assert_eq!(rejected_field(&(extra.to_owned() + &minimal())), field);
        }
    }

    #[test]
    fn the_model_file_cannot_leave_its_directory() {
        for file in ["../m.gguf", "/m.gguf", "m.bin", ""] {
            let text = minimal().replace("m.gguf", file);
            assert_eq!(rejected_field(&text), "models.roles.principal.file");
        }
        let text = minimal().replace("aaaa", "AAAA");
        assert_eq!(rejected_field(&text), "models.roles.principal.sha256");
        let text = minimal() + "temperature = nan\n";
        assert_eq!(rejected_field(&text), "models.roles.principal.temperature");
    }

    #[test]
    fn past_tasks_can_be_turned_off() {
        let model = format!(
            "[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{}\"\n",
            "a".repeat(64)
        );
        assert!(Config::parse(&model).unwrap().past_tasks);
        let off = format!("{model}[memory]\npast_tasks = false\n");
        assert!(!Config::parse(&off).unwrap().past_tasks);
    }
}

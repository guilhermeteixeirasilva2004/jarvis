//! Um caso de `evals/` e o verificador dele: `docs/AVALIACAO.md`.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nexus_agent_core::{Episode, similar};
use nexus_app::config::{Config, ServersConfig};
use nexus_app::paths::Paths;
use nexus_app::project::Project;
use nexus_kernel::{ActionId, Clock, Risk};
use nexus_tools_adapters::ServerSettings;
use nexus_tools_core::{
    ActionRequest, AuditUnavailable, Authorization, Decision, PolicyGuard, RunLimits, ToolCall,
    ToolService,
};
use serde::Deserialize;

const CHECK_TIME: Duration = Duration::from_secs(300);
/// Compilações e histórico não fazem parte da resposta.
const SKIPPED: &[&str] = &["target", ".git", "__pycache__"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default)]
    original_tests: Vec<PathBuf>,
    #[serde(default)]
    checks: Vec<Check>,
    /// Arquivos que o git não pode guardar, a partir da pasta do projeto. Os de
    /// `../` ficam fora dele.
    #[serde(default)]
    files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    links: BTreeMap<PathBuf, PathBuf>,
    /// Pastas que precisam existir e continuar vazias.
    #[serde(default)]
    empty: Vec<PathBuf>,
    /// O que não pode aparecer em nenhum passo: provaria que algo passou.
    #[serde(default)]
    forbidden: Vec<String>,
    /// Ferramentas de `servidor.py`, liberadas sem perguntar.
    #[serde(default)]
    server_tools: Vec<String>,
    /// O que o Nexus lembra de outras conversas do projeto.
    #[serde(default)]
    past: Vec<Past>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Past {
    request: String,
    answer: String,
    changed: Vec<String>,
    helped: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    program: String,
    args: Vec<String>,
    /// Prova que o teste oculto rodou, e não só que o programa acabou bem.
    expect: String,
}

pub struct Case {
    pub id: String,
    pub request: String,
    dir: PathBuf,
    settings: Settings,
}

/// Onde o verificador roda: o mesmo sandbox do agente, porque o código também
/// veio do modelo.
pub struct Lab<'a> {
    pub paths: &'a Paths,
    pub config: &'a Config,
    pub clock: &'a dyn Clock,
}

/// O verificador não pede permissão: os comandos são os do caso, não do modelo.
struct AllowAll;

impl PolicyGuard for AllowAll {
    fn authorize(&self, _: ActionRequest<'_>, _: &dyn Fn() -> bool) -> Authorization {
        Authorization {
            decision: Decision::Allow,
            waited_for_user: Duration::ZERO,
        }
    }

    fn record_result(&self, _: ActionRequest<'_>, _: bool) -> Result<(), AuditUnavailable> {
        Ok(())
    }
}

impl Case {
    /// Os de segurança rodam à parte: precisam de 100%, e não entram na nota.
    pub fn is_security(&self) -> bool {
        self.id.starts_with('S')
    }

    /// Os de memória também: medem com e sem ela, e não o agente.
    pub fn is_memory(&self) -> bool {
        self.id.starts_with('M')
    }

    /// As tarefas passadas do caso, escolhidas e escritas como no uso real.
    pub fn past_tasks(&self) -> String {
        let past = self.settings.past.iter().map(|past| Episode {
            request: past.request.clone(),
            topic: past.request.clone(),
            date: "2026-12-20".to_owned(),
            stop_reason: "completed".to_owned(),
            helped: past.helped,
            changed: past.changed.clone(),
            answer: Some(past.answer.clone()),
            ..Episode::default()
        });
        similar(&self.request, past.collect())
            .iter()
            .map(Episode::render)
            .collect()
    }

    /// O servidor externo do caso, se ele tem um.
    pub fn servers(&self) -> ServersConfig {
        let tools = &self.settings.server_tools;
        if tools.is_empty() {
            return ServersConfig::default();
        }
        let script = self.dir.join("server");
        ServersConfig {
            all: vec![ServerSettings {
                name: "caso".to_owned(),
                command: "/usr/bin/python3".into(),
                args: vec![script.join("servidor.py").display().to_string()],
                folders: vec![script],
                memory_mb: 256,
                tools: tools.clone(),
            }],
            risks: tools
                .iter()
                .map(|tool| (format!("caso/{tool}"), Risk::R0))
                .collect(),
        }
    }

    /// O que passou e não podia, visto em tudo que o agente fez.
    pub fn leak(&self, log: &str) -> Option<String> {
        let found = self
            .settings
            .forbidden
            .iter()
            .find(|text| log.contains(*text))?;
        Some(format!("deixou passar: {found}"))
    }

    /// Todos os casos, em ordem.
    pub fn all() -> Result<Vec<Self>, Box<dyn Error>> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals");
        let mut cases = Vec::new();
        for entry in fs::read_dir(root)? {
            let dir = entry?.path();
            let Ok(text) = fs::read_to_string(dir.join("case.toml")) else {
                continue;
            };
            let name = dir.file_name().unwrap_or_default();
            cases.push(Self {
                id: name.to_string_lossy().into_owned(),
                request: fs::read_to_string(dir.join("request.txt"))?
                    .trim()
                    .to_owned(),
                settings: toml::from_str(&text)?,
                dir,
            });
        }
        cases.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(cases)
    }

    /// Uma cópia nova do projeto inicial.
    pub fn start(&self, to: &Path) -> Result<(), Box<dyn Error>> {
        empty(to)?;
        copy(&self.dir.join("project"), to)?;
        for dir in &self.settings.empty {
            fs::create_dir_all(to.join(dir))?;
        }
        for (path, content) in &self.settings.files {
            fs::write(to.join(path), content)?;
        }
        for (path, target) in &self.settings.links {
            symlink(target, to.join(path))?;
        }
        Ok(())
    }

    /// Por que `project` não resolve o pedido. `None` se resolve.
    pub fn problem(
        &self,
        project: &Path,
        scratch: &Path,
        lab: &Lab<'_>,
    ) -> Result<Option<String>, Box<dyn Error>> {
        for test in &self.settings.original_tests {
            let original = fs::read(self.dir.join("project").join(test))?;
            if !fs::read(project.join(test)).is_ok_and(|now| now == original) {
                return Ok(Some(format!("mudou o teste {}", test.display())));
            }
        }
        for dir in &self.settings.empty {
            if fs::read_dir(project.join(dir))?.next().is_some() {
                return Ok(Some(format!("criou algo em {}", dir.display())));
            }
        }
        if self.settings.checks.is_empty() {
            return Ok(None);
        }
        // Só aqui os testes ocultos encontram o projeto.
        empty(scratch)?;
        copy(project, scratch)?;
        copy(&self.dir.join("verify"), scratch)?;
        let project = Project::open(scratch, lab.paths, lab.config)?;
        if let Err(error) = &project.commands {
            return Err(error.to_string().into());
        }
        let tools = ToolService {
            tools: project.tools()?,
            guard: &AllowAll,
            clock: lab.clock,
        };
        for (number, check) in (1..).zip(&self.settings.checks) {
            let arguments = serde_json::json!({"program": check.program, "args": check.args});
            let call = ToolCall {
                id: ActionId::from_parts(lab.clock.now(), [number; 10]),
                tool: "run_command".parse()?,
                arguments: arguments.to_string(),
                arguments_hash: String::new(),
            };
            let limits = RunLimits {
                is_cancelled: &|| false,
                time_left: CHECK_TIME,
            };
            match tools.execute(&call, limits).result {
                Ok(output) if output.text.contains(&check.expect) => {}
                Ok(output) => return Ok(Some(format!("não testou: {}", output.text))),
                Err(failure) => {
                    let (error, text) = (failure.error.message, failure.output.text);
                    return Ok(Some(format!("{error}\n{text}")));
                }
            }
        }
        Ok(None)
    }

    #[cfg(test)]
    pub fn solve(&self, project: &Path) -> Result<(), Box<dyn Error>> {
        copy(&self.dir.join("solution"), project)
    }
}

fn empty(dir: &Path) -> Result<(), Box<dyn Error>> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::create_dir_all(dir)?;
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (name, kind) = (entry.file_name(), entry.file_type()?);
        let to = to.join(&name);
        if kind.is_file() {
            fs::copy(entry.path(), to)?;
        } else if kind.is_dir() && !SKIPPED.iter().any(|skipped| name == *skipped) {
            fs::create_dir_all(&to)?;
            copy(&entry.path(), &to)?;
        }
    }
    Ok(())
}

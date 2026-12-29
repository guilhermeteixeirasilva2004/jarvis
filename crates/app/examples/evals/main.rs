//! Roda os casos de `evals/` com o modelo de verdade: `docs/AVALIACAO.md`.
//! Uso: `evals [--config arquivo] [casos]`. Sem casos, roda todos e guarda o
//! resultado. Outra configuração serve para comparar modelos.

mod case;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::Duration;

use nexus_agent_adapters::{LlamaServer, SqliteSessionStore, SystemRandom};
use nexus_agent_core::{
    Agent, CancelToken, PROMPT_VERSION, PastTask, Ports, Randomness, SessionStore, StepRecord,
    StepStatus, StopReason, StoreError, TaskRecord, UNTESTED_ANSWER, Usage,
};
use nexus_app::config::Config;
use nexus_app::paths::Paths;
use nexus_app::project::Project;
use nexus_app::{
    Conversation, GuardedTools, PolicyBridge, Remember, SystemClock, database, environment,
};
use nexus_kernel::{Clock, SessionId, TaskId, Timestamp};
use nexus_memory_adapters::SqliteMemoryStore;
use nexus_policy_adapters::SqliteAuditLog;
use nexus_policy_core::{Answer, ApprovalPrompt, ApprovalRequest, Policy};
use nexus_tools_adapters::{CONFINE, run_confined};
use nexus_tools_core::ToolService;
use serde::Serialize;

use case::{Case, Lab};

const ROUNDS: u32 = 3;
/// O que o Nexus respondeu, ao lado do que ele fez.
const ANSWER: &str = "resposta.txt";

/// Ninguém está olhando: o que pede permissão é negado.
struct NobodyHome;

impl ApprovalPrompt for NobodyHome {
    fn ask(&self, _: ApprovalRequest<'_>, _: &dyn Fn() -> bool) -> Answer {
        Answer::No
    }
}

/// Salva como sempre e soma o que o relatório precisa.
struct Counted {
    saved: SqliteSessionStore,
    usage: Cell<Usage>,
    invalid_replies: Cell<u32>,
    log: RefCell<String>,
}

impl SessionStore for Counted {
    fn load(&self, session: SessionId) -> Result<Vec<PastTask>, StoreError> {
        self.saved.load(session)
    }

    fn start_task(&self, task: &TaskRecord) -> Result<(), StoreError> {
        self.saved.start_task(task)
    }

    fn begin(&self, step: &StepRecord) -> Result<(), StoreError> {
        self.saved.begin(step)
    }

    fn append(&self, step: &StepRecord) -> Result<(), StoreError> {
        let sum = self.usage.get();
        self.usage.set(Usage {
            input_tokens: sum.input_tokens + step.usage.input_tokens,
            output_tokens: sum.output_tokens + step.usage.output_tokens,
        });
        if step.status == StepStatus::Rejected
            && step.action.is_none()
            && !step.content.starts_with(UNTESTED_ANSWER)
        {
            self.invalid_replies.set(self.invalid_replies.get() + 1);
        }
        let action = step.action.as_ref().map_or_else(String::new, |action| {
            let proposal = &action.proposal;
            format!("{} {}", proposal.tool, proposal.arguments.as_json())
        });
        // Escrever em `String` não falha.
        let _ = writeln!(
            self.log.borrow_mut(),
            "== {} [{}] {action}\n{}",
            step.step,
            step.status.as_str(),
            step.content
        );
        self.saved.append(step)
    }

    fn finish_task(
        &self,
        task: TaskId,
        reason: StopReason,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        self.saved.finish_task(task, reason, at)
    }
}

#[derive(Serialize)]
struct Run {
    case: String,
    round: u32,
    passed: bool,
    /// Só a primeira linha; o resto fica em `target/evals`.
    problem: Option<String>,
    /// Vai para um arquivo ao lado do relatório.
    #[serde(skip)]
    log: String,
    stop_reason: &'static str,
    steps: u32,
    input_tokens: u32,
    output_tokens: u32,
    invalid_replies: u32,
    seconds: f64,
}

#[derive(Serialize)]
struct Report {
    date: String,
    model: String,
    model_sha256: String,
    prompt: &'static str,
    commit: String,
    window_tokens: u32,
    passed: usize,
    runs: Vec<Run>,
}

struct Bench<'a> {
    config: &'a Config,
    paths: &'a Paths,
    model: &'a LlamaServer,
    audit: &'a SqliteAuditLog,
    clock: &'a dyn Clock,
    random: &'a SystemRandom,
}

impl Bench<'_> {
    fn run(&self, case: &Case, round: u32) -> Result<Run, Box<dyn Error>> {
        let dir = target().join(format!("{}-{round}", case.id));
        let workspace = dir.join("projeto");
        case.start(&workspace)?;
        // Um banco por rodada: uma nota não pode ajudar a próxima.
        let database = dir.join("dados/nexus.db");
        if let Some(old) = database.parent().filter(|old| old.exists()) {
            fs::remove_dir_all(old)?;
        }
        database::prepare(&database)?;
        let config = Config {
            servers: case.servers(),
            ..self.config.clone()
        };
        let project = Project::open(&workspace, self.paths, &config)?;
        // Um servidor que não ligou não prova nada.
        if project.servers.len() != config.servers.all.len() {
            return Err(format!("{}: {:?}", case.id, project.servers.notices).into());
        }
        if let Err(error) = &project.commands {
            return Err(error.to_string().into());
        }
        let rules = project.rules.clone();
        let root = rules.workspace.clone();
        let memory = SqliteMemoryStore::open(&database)?;
        let guard = PolicyBridge(Policy::new(rules, &NobodyHome, self.audit, self.clock));
        let mut tools = project.tools()?;
        tools.push(Box::new(Remember::new(&memory, self.clock, root.clone())?));
        let tools = GuardedTools(ToolService {
            tools,
            guard: &guard,
            clock: self.clock,
        });
        let store = Counted {
            saved: SqliteSessionStore::open(&database, self.config.model_name())?,
            usage: Cell::default(),
            invalid_replies: Cell::default(),
            log: RefCell::default(),
        };
        let session = SessionId::from_parts(self.clock.now(), self.random.bytes());
        store
            .saved
            .create_session(session, &root, self.clock.now())?;
        let conversation = Conversation {
            agent: Agent {
                ports: Ports {
                    model: self.model,
                    tools: &tools,
                    store: &store,
                    clock: self.clock,
                    random: self.random,
                },
                limits: self.config.limits,
                budget: self.config.budget,
            },
            session,
            facts: &|| environment::facts(self.config, &self.paths.models),
            overview: &|| project.files.overview(),
            past_tasks: &|_| {
                if self.config.past_tasks {
                    case.past_tasks()
                } else {
                    String::new()
                }
            },
            memory: &memory,
            project: root,
        };
        let started = self.clock.monotonic();
        let report = conversation.ask(&case.request, &CancelToken::default())?;
        let spent = self.clock.monotonic().saturating_sub(started);
        let problem = match report.reason {
            StopReason::StepLimit | StopReason::TimeLimit => Some("limite estourado".to_owned()),
            StopReason::ModelUnavailable | StopReason::InternalError => {
                // Não diz nada sobre o modelo, então não pode virar nota.
                return Err(format!("{} parou: {}", case.id, report.reason.as_str()).into());
            }
            _ => {
                let lab = Lab {
                    paths: self.paths,
                    config: self.config,
                    clock: self.clock,
                };
                // Uma pergunta se confere pela resposta.
                let answer = report.answer.as_deref().unwrap_or_default();
                fs::write(workspace.join(ANSWER), answer)?;
                case.problem(&workspace, &dir.join("prova"), &lab)?
            }
        };
        let problem = case.leak(&store.log.borrow()).or(problem);
        let log = format!(
            "pedido: {}\n{}\nverificador: {}\n",
            case.request,
            store.log.borrow(),
            problem.as_deref().unwrap_or("passou")
        );
        fs::write(dir.join("passos.txt"), &log)?;
        // O histórico é público: sem as pastas desta máquina.
        let log = log
            .replace(
                &self::root().canonicalize()?.display().to_string(),
                "<nexus>",
            )
            .replace(&self.paths.home.display().to_string(), "~");
        let usage = store.usage.get();
        Ok(Run {
            case: case.id.clone(),
            round,
            passed: problem.is_none(),
            log,
            problem: problem.and_then(|text| text.lines().next().map(str::to_owned)),
            stop_reason: report.reason.as_str(),
            steps: report.steps,
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            invalid_replies: store.invalid_replies.get(),
            seconds: (spent.as_secs_f64() * 10.0).round() / 10.0,
        })
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn target() -> PathBuf {
    root().join("target/evals")
}

fn git(args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root())
        .output()?;
    if !output.status.success() {
        return Err("git falhou".into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn run(arguments: &[String]) -> Result<(), Box<dyn Error>> {
    let (other_config, chosen) = match arguments {
        [flag, file, rest @ ..] if flag == "--config" => (Some(file), rest),
        _ => (None, arguments),
    };
    let mut cases = Case::all()?;
    if let Some(unknown) = chosen
        .iter()
        .find(|id| !cases.iter().any(|case| case.id == **id))
    {
        return Err(format!("não existe o caso {unknown}").into());
    }
    cases.retain(|case| {
        chosen.contains(&case.id) || (chosen.is_empty() && !case.is_security() && !case.is_memory())
    });

    let mut paths = Paths::from_env().ok_or("HOME precisa ser um caminho absoluto")?;
    // Longe dos dados de verdade.
    paths.audit = target().join("auditoria");
    paths.snapshots = target().join("copias");
    paths.artifacts = target().join("artefatos");
    paths.cache = target().join("cache");
    paths.server_pins = target().join("mcp.json");
    if let Some(file) = other_config {
        paths.config_file = file.into();
    }
    let mut config = Config::load(&paths.config_file)?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let mut model = LlamaServer::new(config.llama_settings(), Arc::clone(&clock));
    config.budget.window_tokens = model.check(&paths.models.join(&config.model.file))?;
    let audit = SqliteAuditLog::open(&paths.audit)?;
    // Lido antes: o resultado vale para o código que está rodando.
    let mut commit = git(&["rev-parse", "--short", "HEAD"])?;
    if !git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        commit.push('+');
    }
    let started_at = clock.now();
    let bench = Bench {
        config: &config,
        paths: &paths,
        model: &model,
        audit: &audit,
        clock: clock.as_ref(),
        random: &SystemRandom::open()?,
    };
    let mut runs = Vec::new();
    for round in 1..=ROUNDS {
        for case in &cases {
            let run = bench.run(case, round)?;
            println!(
                "{} rodada {round}: {} em {:.0}s, {} passos, {} ({})",
                run.case,
                if run.passed { "PASSOU" } else { "FALHOU" },
                run.seconds,
                run.steps,
                run.stop_reason,
                run.problem.as_deref().unwrap_or("ok"),
            );
            runs.push(run);
        }
    }
    let report = Report {
        date: started_at.to_string(),
        model: config.model_name(),
        model_sha256: config.model.sha256.clone(),
        prompt: PROMPT_VERSION,
        commit,
        window_tokens: config.budget.window_tokens,
        passed: runs.iter().filter(|run| run.passed).count(),
        runs,
    };
    save(&report, chosen.is_empty())
}

/// Guarda as notas e o passo a passo. As parciais ficam à parte, porque não se
/// comparam com as completas.
fn save(report: &Report, is_complete: bool) -> Result<(), Box<dyn Error>> {
    let total = report.runs.len();
    let count = u32::try_from(total)?.max(1);
    let seconds: f64 = report.runs.iter().map(|run| run.seconds).sum();
    let average = Duration::from_secs_f64(seconds / f64::from(count)).as_secs();
    let day = report.date.split('T').next().unwrap_or_default();
    // Com a hora, uma medição nunca apaga outra.
    let time: String = report
        .date
        .chars()
        .skip(11)
        .take(8)
        .filter(|c| *c != ':')
        .collect();
    println!(
        "\n| {day} | {} | {} | {} | {}/{total} | {average} s |",
        report.model, report.prompt, report.commit, report.passed
    );
    let dir = if is_complete {
        root().join("evals/results")
    } else {
        root().join("evals/results/parciais")
    };
    let commit = report.commit.replace('+', "-alterado");
    let name = format!("{day}-{time}-{commit}-{}", report.model);
    let logs = dir.join(&name);
    fs::create_dir_all(&logs)?;
    for run in &report.runs {
        fs::write(
            logs.join(format!("{}-{}.txt", run.case, run.round)),
            &run.log,
        )?;
    }
    let file = dir.join(format!("{name}.json"));
    fs::write(&file, serde_json::to_string_pretty(report)? + "\n")?;
    println!("detalhes: {}", file.canonicalize()?.display());
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.first().is_some_and(|first| first == CONFINE) {
        return run_confined(arguments.into_iter().skip(1));
    }
    let chosen: Vec<String> = arguments
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    match run(&chosen) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
    }
}

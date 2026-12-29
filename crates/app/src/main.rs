//! Processo principal do Nexus. Confere o ambiente e abre a conversa.

use std::io::IsTerminal;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use nexus_agent_adapters::{CheckError, LlamaServer, SessionError, SqliteSessionStore};
use nexus_app::chat::{Chat, ChatError};
use nexus_app::config::{Config, ConfigError};
use nexus_app::database::{self, DatabaseError};
use nexus_app::desktop::{self, Link, Service};
use nexus_app::gpu::{self, Cost, Fit};
use nexus_app::memory::{self, MemoryError};
use nexus_app::model_file::{self, ModelFileError};
use nexus_app::model_server::{self, Launch, StartError};
use nexus_app::notes::{Notes, NotesError};
use nexus_app::paths::Paths;
use nexus_app::project::Project;
use nexus_app::startup;
use nexus_app::{Interrupts, Screen, SystemClock, View, undo};
use nexus_kernel::Clock;
use nexus_memory_adapters::SqliteMemoryStore;
use nexus_policy_adapters::{OpenAuditError, SqliteAuditLog, stdin_lines};
use nexus_policy_core::{escape_for_terminal, mentions_secret};
use nexus_telemetry::TelemetryError;
use nexus_tools_adapters::{CONFINE, History, Workspace, run_confined};

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("a variável HOME precisa ser um caminho absoluto")]
    NoHome,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Telemetry(#[from] TelemetryError),
    #[error(transparent)]
    Audit(#[from] OpenAuditError),
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error(transparent)]
    Sessions(#[from] SessionError),
    #[error("{USAGE}")]
    Usage,
    #[error("a variável XDG_RUNTIME_DIR precisa ser um caminho absoluto")]
    NoRuntime,
    #[error("não há um servidor externo com esse nome na configuração")]
    UnknownServer,
    #[error("conversar precisa de um terminal")]
    NoTerminal,
    #[error(transparent)]
    Chat(#[from] ChatError),
    #[error(transparent)]
    Notes(#[from] NotesError),
    #[error(transparent)]
    ModelFile(#[from] ModelFileError),
    #[error(transparent)]
    ModelServer(#[from] CheckError),
    #[error(transparent)]
    ModelStart(#[from] StartError),
    #[error(transparent)]
    Memory(#[from] MemoryError),
    #[error("não consegui desfazer: {0}")]
    Undo(std::io::Error),
    #[error("não consegui ler o arquivo do modelo: {0}")]
    ModelSize(std::io::Error),
    #[error("não consegui gravar as métricas: {0}")]
    Metrics(#[from] std::io::Error),
}

const USAGE: &str = "uso:
  nexusd            confere o ambiente e encerra
  nexusd conversar  conversa no projeto da pasta atual
  nexusd servir     espera a interface no soquete local
  nexusd desfazer   volta a última ação no projeto da pasta atual
  nexusd notas      vê e muda as notas
  nexusd limites    limita a RAM do modelo e dos comandos
  nexusd mcp        mostra as ferramentas externas
  nexusd modelo     liga o modelo, com o que couber na placa agora
  nexusd ajuste     diz quanto do modelo cabe na placa agora";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Check,
    Terminal,
    Window,
    /// Ligado pela janela: sai com ela, mesmo se ela cair.
    OwnedWindow,
}

impl Mode {
    fn is_window(self) -> bool {
        matches!(self, Self::Window | Self::OwnedWindow)
    }
}

/// Confere tudo e, se for para conversar, só então abre o projeto.
fn run(mode: Mode) -> Result<(), AppError> {
    if mode == Mode::Terminal && !std::io::stdin().is_terminal() {
        return Err(AppError::NoTerminal);
    }
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    let mut config = Config::load(&paths.config_file)?;
    let metrics_file = nexus_telemetry::init(&paths.state, Arc::clone(&clock), config.log_level)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "nexusd started");

    // Vem antes de tudo: com a auditoria alterada, o Nexus não trabalha.
    let audit = SqliteAuditLog::open(&paths.audit)
        .inspect_err(|error| tracing::error!(%error, "audit check failed"))?;

    database::prepare(&paths.database)
        .inspect_err(|error| tracing::error!(%error, "database is not usable"))?;
    let store = SqliteSessionStore::open(&paths.database, config.model_name())?;
    for task in startup::recover(&store, clock.as_ref())? {
        eprintln!("{}", startup::warning(&task));
    }
    startup::delete_expired(&paths, &store, clock.now());

    let model = paths.models.join(&config.model.file);
    model_file::verify(
        &model,
        &config.model.sha256,
        &paths.state.join("model-check"),
    )
    .inspect_err(|error| tracing::error!(%error, "model check failed"))?;
    let screen = Rc::new(Screen::new(Box::new(std::io::stdout())));
    let link = Rc::new(Link::default());
    let view: Rc<dyn View> = if mode.is_window() {
        link.clone()
    } else {
        screen.clone()
    };
    let watcher = Rc::clone(&view);
    let mut server = LlamaServer::new(config.llama_settings(), Arc::clone(&clock))
        .watched_by(move |event| watcher.live(event));
    // O teto de memória vem antes do modelo, que é quem mais usa.
    let _own_server = if mode.is_window() {
        memory::limit(&paths, config.reserve_mb)?;
        model_server::ensure(&paths, config.server.address, &mut server, &model)
            .inspect_err(|error| tracing::error!(%error, "model server did not start"))?
    } else {
        None
    };
    let window = server
        .check(&model)
        .inspect_err(|error| tracing::error!(%error, "model server check failed"))?;
    if window < config.budget.window_tokens {
        eprintln!(
            "O modelo abriu com contexto de {window} tokens, em vez de {}.",
            config.budget.window_tokens
        );
        config.budget.window_tokens = window;
        config.budget.reserve_output_tokens = config.budget.reserve_output_tokens.min(window / 2);
    }
    if let Some(free) = gpu::free_mb().and_then(|free| u32::try_from(free).ok()) {
        metrics::gauge!("nexus_system_free_bytes", "resource" => "vram")
            .set(f64::from(free) * 1_048_576.0);
    }
    tracing::info!(model = config.model.file, window, "model server ready");

    metrics::gauge!("nexus_start_duration_seconds").set(clock.monotonic().as_secs_f64());
    if mode != Mode::Check {
        // Antes de qualquer comando, mesmo que o modelo tenha sido ligado à mão.
        let ceiling = memory::limit(&paths, config.reserve_mb)?;
        tracing::info!(ceiling, "memory limited");
        let interrupts = Interrupts::listen().map_err(ChatError::Terminal)?;
        if mode == Mode::OwnedWindow {
            interrupts
                .leave_when_closed(std::io::stdin())
                .map_err(ChatError::Terminal)?;
        }
        let chat = Chat {
            paths: &paths,
            config: &config,
            clock: clock.as_ref(),
            audit: &audit,
            store: &store,
            model: &server,
            view: view.as_ref(),
        };
        if mode.is_window() {
            let socket = desktop::socket_path(&paths.runtime).ok_or(AppError::NoRuntime)?;
            Service {
                chat,
                link: &link,
                interrupts: &interrupts,
            }
            .run(&socket)?;
        } else {
            chat.run(
                &std::env::current_dir().map_err(ChatError::Project)?,
                &stdin_lines(),
                &screen,
                &interrupts,
            )?;
        }
    }
    metrics_file.save()?;
    tracing::info!("nexusd stopped");
    Ok(())
}

/// O `just modelo` chama antes de ligar o modelo.
fn limits() -> Result<(), AppError> {
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    let config = Config::load(&paths.config_file)?;
    let ceiling = memory::limit(&paths, config.reserve_mb)?;
    println!("O Nexus inteiro usa até {ceiling} MB de RAM.");
    Ok(())
}

/// Opções do `llama-server` para a memória livre na placa. O `just modelo` as usa
/// como estão; os avisos vão para a saída de erros.
fn adjust() -> Result<(), AppError> {
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    let config = Config::load(&paths.config_file)?;
    let fit = fit(&paths, &config)?;
    println!("-c {} -ngl {}", fit.window_tokens, fit.layers);
    Ok(())
}

/// Vira o `llama-server`. Quem chama escolhe o grupo de memória.
fn serve_model(file: Option<&str>, port: Option<&str>) -> Result<(), AppError> {
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    let config = Config::load(&paths.config_file)?;
    let fit = fit(&paths, &config)?;
    let error = model_server::become_server(
        &paths,
        &Launch {
            model: &paths.models.join(file.unwrap_or(&config.model.file)),
            window_tokens: fit.window_tokens,
            layers: fit.layers,
            port: port.map_or(Ok(config.server.address.port()), |port| {
                port.parse().map_err(|_| AppError::Usage)
            })?,
        },
    );
    Err(StartError::Spawn(error).into())
}

fn fit(paths: &Paths, config: &Config) -> Result<Fit, AppError> {
    let cost = Cost::of(&config.model.file);
    let wanted = cost.whole(config.budget.window_tokens);
    let file_mb = std::fs::metadata(paths.models.join(&config.model.file))
        .map_err(AppError::ModelSize)?
        .len()
        / 1_048_576;
    let fit = gpu::free_mb().map_or_else(
        || {
            eprintln!("Não consegui ler a memória da placa; ligando com o modelo inteiro nela.");
            wanted
        },
        |free| {
            let window = wanted.window_tokens;
            gpu::fit(cost, window, file_mb, free, config.vram_reserve_mb)
        },
    );
    if fit != wanted {
        eprintln!(
            "Pouca memória livre na placa: contexto de {} tokens e {} de {} camadas nela. \
             Para voltar ao normal, feche o que usa a placa e ligue de novo.",
            fit.window_tokens, fit.layers, wanted.layers
        );
    }
    Ok(fit)
}

fn undo_last() -> Result<(), AppError> {
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    // A trava da auditoria garante que não há uma conversa mudando os arquivos.
    let _audit = SqliteAuditLog::open(&paths.audit)?;
    let history = History::open(&paths.snapshots).map_err(AppError::Undo)?;
    std::env::current_dir()
        .and_then(|directory| Workspace::open(&directory, mentions_secret))
        .and_then(|workspace| {
            undo::undo(
                &history,
                &workspace,
                &mut std::io::stdin().lock(),
                &mut std::io::stdout(),
            )
        })
        .map_err(AppError::Undo)
}

/// Mostra o que cada servidor externo oferece neste projeto e, com `accept`, aceita
/// o que mudou nele.
fn external_tools(accept: Option<&str>) -> Result<(), AppError> {
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    let config = Config::load(&paths.config_file)?;
    if let Some(name) = accept
        && !config.servers.all.iter().any(|server| server.name == name)
    {
        return Err(AppError::UnknownServer);
    }
    // Nenhuma conversa pode estar usando o que foi aceito antes.
    let _audit = SqliteAuditLog::open(&paths.audit)?;
    let project = std::env::current_dir()
        .and_then(|directory| Project::accepting(&directory, &paths, &config, accept))
        .map_err(ChatError::Project)?;
    if let Err(error) = &project.commands {
        println!("Sem sandbox, nenhum servidor externo liga: {error}");
    }
    if config.servers.all.is_empty() {
        println!("Nenhum servidor externo na configuração.");
    }
    for (name, description) in project.servers.describe() {
        println!("{name}\n  {}", escape_for_terminal(description));
    }
    for notice in &project.servers.notices {
        println!("{}", escape_for_terminal(notice));
    }
    Ok(())
}

/// Não liga a telemetria nem confere a auditoria: só mexe nas notas.
fn notes(arguments: &[&str]) -> Result<(), AppError> {
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    database::prepare(&paths.database)?;
    let store = SqliteMemoryStore::open(&paths.database).map_err(NotesError::from)?;
    Notes {
        store: &store,
        clock: &SystemClock::new(),
        directory: &std::env::current_dir()
            .and_then(|dir| dir.canonicalize())
            .map_err(NotesError::from)?,
        home: &paths.home.canonicalize().map_err(NotesError::from)?,
    }
    .run(arguments, &mut std::io::stdout())?;
    Ok(())
}

fn main() -> ExitCode {
    // O Nexus dentro do sandbox. Antes de tudo: ali não há pasta nem telemetria.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|first| first == CONFINE)
    {
        return run_confined(std::env::args_os().skip(2));
    }
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        [] => run(Mode::Check),
        ["conversar"] => run(Mode::Terminal),
        ["servir"] => run(Mode::Window),
        // Só a janela usa: ela segura a outra ponta da entrada.
        ["servir", "--com-a-janela"] => run(Mode::OwnedWindow),
        ["ajuste"] => adjust(),
        ["modelo"] => serve_model(None, None),
        ["modelo", file, port] => serve_model(Some(file), Some(port)),
        ["desfazer"] => undo_last(),
        ["limites"] => limits(),
        ["mcp"] => external_tools(None),
        ["mcp", "aceitar", server] => external_tools(Some(server)),
        ["notas", rest @ ..] => notes(rest),
        _ => Err(AppError::Usage),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("nexusd: {error}");
            ExitCode::FAILURE
        }
    }
}

//! Processo principal do Jarvis. Por enquanto confere o ambiente e encerra.

use std::process::ExitCode;
use std::sync::Arc;

use jarvis_agent_adapters::{CheckError, LlamaServer, SessionError, SqliteSessionStore};
use jarvis_app::SystemClock;
use jarvis_app::config::{Config, ConfigError};
use jarvis_app::database::{self, DatabaseError};
use jarvis_app::model_file::{self, ModelFileError};
use jarvis_app::notes::{Notes, NotesError};
use jarvis_app::paths::Paths;
use jarvis_app::startup;
use jarvis_kernel::Clock;
use jarvis_memory_adapters::SqliteMemoryStore;
use jarvis_policy_adapters::{OpenAuditError, SqliteAuditLog};
use jarvis_telemetry::TelemetryError;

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
    #[error(transparent)]
    Notes(#[from] NotesError),
    #[error(transparent)]
    ModelFile(#[from] ModelFileError),
    #[error(transparent)]
    ModelServer(#[from] CheckError),
    #[error("não consegui gravar as métricas: {0}")]
    Metrics(#[from] std::io::Error),
}

fn run() -> Result<(), AppError> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let paths = Paths::from_env().ok_or(AppError::NoHome)?;
    let config = Config::load(&paths.config_file)?;
    let metrics_file = jarvis_telemetry::init(&paths.state, Arc::clone(&clock), config.log_level)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "jarvisd started");

    // Vem antes de tudo: com a auditoria alterada, o Jarvis não trabalha.
    let _audit = SqliteAuditLog::open(&paths.audit)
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
    LlamaServer::new(config.llama_settings(), Arc::clone(&clock))
        .check(&model)
        .inspect_err(|error| tracing::error!(%error, "model server check failed"))?;
    tracing::info!(model = config.model.file, "model server ready");

    metrics::gauge!("jarvis_start_duration_seconds").set(clock.monotonic().as_secs_f64());
    metrics_file.save()?;
    tracing::info!("jarvisd stopped");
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
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        [] => run(),
        ["notas", rest @ ..] => notes(rest),
        _ => Err(NotesError::Usage.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("jarvisd: {error}");
            ExitCode::FAILURE
        }
    }
}

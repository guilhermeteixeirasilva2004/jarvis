//! Processo principal do Jarvis. Por enquanto só liga a telemetria e encerra.

mod system_clock;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use jarvis_kernel::Clock;
use jarvis_telemetry::{Level, TelemetryError};
use system_clock::SystemClock;

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("a variável HOME precisa ser um caminho absoluto")]
    NoHome,
    #[error(transparent)]
    Telemetry(#[from] TelemetryError),
    #[error("não consegui gravar as métricas: {0}")]
    Metrics(#[from] std::io::Error),
}

fn state_dir() -> Result<PathBuf, AppError> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".local/state/jarvis"))
        .ok_or(AppError::NoHome)
}

fn run() -> Result<(), AppError> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let metrics_file = jarvis_telemetry::init(&state_dir()?, Arc::clone(&clock), Level::INFO)?;

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "jarvisd started");
    metrics::gauge!("jarvis_start_duration_seconds").set(clock.monotonic().as_secs_f64());
    metrics_file.save()?;
    tracing::info!("jarvisd stopped");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("jarvisd: {error}");
            ExitCode::FAILURE
        }
    }
}

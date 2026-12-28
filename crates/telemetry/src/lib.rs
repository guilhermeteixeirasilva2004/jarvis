//! Logs JSON e métricas, sempre em arquivos locais. Nada abre porta de rede.

mod log_file;
mod metrics_file;
mod private_fs;
mod subscriber;

use std::io;
use std::path::Path;
use std::sync::Arc;

use jarvis_kernel::Clock;

pub use log_file::LogFile;
pub use metrics_file::MetricsFile;
pub use subscriber::json_subscriber;
pub use tracing::Level;

#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    #[error("não consegui preparar os arquivos de telemetria: {0}")]
    Io(#[from] io::Error),
    #[error("a telemetria já foi iniciada neste processo")]
    AlreadyStarted,
}

/// Liga logs e métricas para o processo inteiro. Só pode ser chamada uma vez.
///
/// `state_dir` recebe `logs/` e `metrics.prom`.
pub fn init(
    state_dir: &Path,
    clock: Arc<dyn Clock>,
    max_level: Level,
) -> Result<MetricsFile, TelemetryError> {
    let log = LogFile::open(&state_dir.join("logs"), Arc::clone(&clock))?;
    tracing::subscriber::set_global_default(json_subscriber(log, clock, max_level))
        .map_err(|_| TelemetryError::AlreadyStarted)?;
    MetricsFile::install(state_dir.join("metrics.prom"))
}

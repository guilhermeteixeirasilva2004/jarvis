use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};

use crate::{TelemetryError, private_fs};

/// Métricas do processo, gravadas em arquivo no formato Prometheus.
pub struct MetricsFile {
    path: PathBuf,
    handle: PrometheusHandle,
}

impl MetricsFile {
    pub(crate) fn install(path: PathBuf) -> Result<Self, TelemetryError> {
        let recorder = PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        metrics::set_global_recorder(recorder).map_err(|_| TelemetryError::AlreadyStarted)?;
        Ok(Self { path, handle })
    }

    /// Troca o arquivo de uma vez: quem lê nunca vê metade do conteúdo.
    pub fn save(&self) -> io::Result<()> {
        let temporary = self.path.with_extension("prom.tmp");
        let mut file = private_fs::replace(&temporary)?;
        file.write_all(self.handle.render().as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, &self.path)
    }
}

impl fmt::Debug for MetricsFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MetricsFile")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

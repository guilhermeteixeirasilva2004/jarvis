use std::fmt;
use std::io::Write;
use std::sync::{Arc, Mutex};

use jarvis_kernel::Clock;
use tracing::{Level, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;

struct ClockTime(Arc<dyn Clock>);

impl FormatTime for ClockTime {
    fn format_time(&self, writer: &mut Writer<'_>) -> fmt::Result {
        write!(writer, "{}", self.0.now())
    }
}

/// Um objeto JSON por linha, com a hora vinda do `Clock` e os spans abertos.
pub fn json_subscriber(
    writer: impl Write + Send + 'static,
    clock: Arc<dyn Clock>,
    max_level: Level,
) -> impl Subscriber + Send + Sync {
    tracing_subscriber::fmt()
        .json()
        .with_current_span(false)
        .with_span_list(true)
        .with_timer(ClockTime(clock))
        .with_max_level(max_level)
        .with_writer(Mutex::new(writer))
        .finish()
}

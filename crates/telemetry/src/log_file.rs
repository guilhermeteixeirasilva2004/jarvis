use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jarvis_kernel::{Clock, Date};

use crate::private_fs;

const RETENTION_DAYS: u64 = 14;
const PREFIX: &str = "jarvis-";
const SUFFIX: &str = ".jsonl";

/// Log com um arquivo por dia (UTC): `jarvis-AAAA-MM-DD.jsonl`.
pub struct LogFile {
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    date: Date,
    file: File,
}

impl LogFile {
    /// Abre o arquivo do dia e apaga os que passaram de 14 dias. A limpeza só
    /// acontece aqui, nunca na troca de dia, para não rodar durante uma tarefa.
    pub fn open(dir: &Path, clock: Arc<dyn Clock>) -> io::Result<Self> {
        private_fs::create_dir(dir)?;
        let now = clock.now();
        remove_older_than(dir, now.minus_days(RETENTION_DAYS - 1).date())?;
        let date = now.date();
        Ok(Self {
            file: private_fs::append(&path_for(dir, date))?,
            dir: dir.to_owned(),
            clock,
            date,
        })
    }
}

impl Write for LogFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let today = self.clock.now().date();
        if today != self.date {
            self.file = private_fs::append(&path_for(&self.dir, today))?;
            self.date = today;
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl fmt::Debug for LogFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogFile")
            .field("dir", &self.dir)
            .field("date", &self.date)
            .finish_non_exhaustive()
    }
}

fn path_for(dir: &Path, date: Date) -> PathBuf {
    dir.join(format!("{PREFIX}{date}{SUFFIX}"))
}

fn remove_older_than(dir: &Path, oldest_kept: Date) -> io::Result<()> {
    let oldest_kept = oldest_kept.to_string();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let expired = name
            .to_str()
            .and_then(log_date)
            .is_some_and(|date| date < oldest_kept.as_str());
        if expired {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Data no nome do arquivo, se ele for mesmo um log nosso. Em `AAAA-MM-DD`, a
/// ordem do texto é a ordem do calendário.
fn log_date(name: &str) -> Option<&str> {
    let date = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let well_formed = date.len() == 10
        && date.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    well_formed.then_some(date)
}

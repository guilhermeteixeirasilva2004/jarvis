use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use jarvis_policy_core::{AuditError, AuditEvent, AuditLog, ChainEntry, GENESIS_HASH};
use rusqlite::{Connection, Row, params};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS audit_events (
  seq        INTEGER PRIMARY KEY,
  at         TEXT NOT NULL,
  action_id  TEXT NOT NULL,
  event      TEXT NOT NULL CHECK (event IN ('denied','authorized','succeeded','failed')),
  tool       TEXT NOT NULL,
  risk       TEXT NOT NULL CHECK (risk IN ('R0','R1','R2','R3','R4','R5')),
  decided_by TEXT NOT NULL CHECK (decided_by IN ('policy','user')),
  detail     TEXT NOT NULL,
  prev_hash  TEXT NOT NULL,
  hash       TEXT NOT NULL UNIQUE
) STRICT;
CREATE TRIGGER IF NOT EXISTS audit_no_update BEFORE UPDATE ON audit_events
BEGIN SELECT RAISE(ABORT, 'audit is append-only'); END;
CREATE TRIGGER IF NOT EXISTS audit_no_delete BEFORE DELETE ON audit_events
BEGIN SELECT RAISE(ABORT, 'audit is append-only'); END;
";

#[derive(Debug, thiserror::Error)]
pub enum OpenAuditError {
    #[error("não consegui abrir a auditoria: {0}")]
    Io(#[from] io::Error),
    #[error("não consegui abrir a auditoria: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "o Jarvis já está aberto em outro lugar, talvez em um terminal; feche a outra conversa e tente de novo"
    )]
    InUse,
    #[error("a auditoria foi alterada: {0}")]
    Tampered(String),
}

/// Um arquivo SQLite por mês, ligados por uma só corrente de hashes.
///
/// `head` guarda o número e o hash do último registro. Sem ele, apagar os
/// registros mais novos passaria despercebido.
pub struct SqliteAuditLog(Mutex<State>);

struct State {
    dir: PathBuf,
    tip: Tip,
    current: Option<(String, Connection)>,
    /// Segura a trava enquanto o Jarvis estiver de pé.
    _lock: File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Tip {
    seq: u64,
    hash: String,
}

impl SqliteAuditLog {
    /// Confere a corrente inteira antes de aceitar novos registros.
    pub fn open(dir: &Path) -> Result<Self, OpenAuditError> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        let lock = private(&dir.join("lock"))?;
        lock.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => OpenAuditError::InUse,
            fs::TryLockError::Error(error) => OpenAuditError::Io(error),
        })?;

        let mut before = Tip::genesis();
        let mut tip = Tip::genesis();
        for month in months(dir)? {
            let connection = connect(dir, &month)?;
            verify(&connection, &mut before, &mut tip)?;
        }
        let head = read_head(dir)?;
        // A queda entre gravar o registro e o `head` deixa um de diferença.
        if head != tip && !(tip.seq > 0 && head == before) {
            return Err(OpenAuditError::Tampered(format!(
                "o último registro deveria ser o {}, e é o {}",
                head.seq, tip.seq
            )));
        }
        if head != tip {
            write_head(dir, &tip)?;
        }
        Ok(Self(Mutex::new(State {
            dir: dir.to_owned(),
            tip,
            current: None,
            _lock: lock,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        match self.0.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl AuditLog for SqliteAuditLog {
    fn append(&self, event: &AuditEvent) -> Result<(), AuditError> {
        self.state()
            .append(event)
            .map_err(|error| AuditError(error.to_string()))
    }
}

impl State {
    fn append(&mut self, event: &AuditEvent) -> Result<(), OpenAuditError> {
        let at = event.at.to_string();
        let action_id = event.action.to_string();
        let entry = ChainEntry {
            seq: self.tip.seq + 1,
            at: &at,
            action_id: &action_id,
            event: event.kind.as_str(),
            tool: event.tool.as_str(),
            risk: event.risk.as_str(),
            decided_by: event.decided_by.as_str(),
            detail: &event.detail,
            prev_hash: &self.tip.hash,
        };
        let hash = entry
            .hash()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let seq = i64::try_from(entry.seq).map_err(io::Error::other)?;

        let month: String = at.chars().take(7).collect();
        connection_for(&self.dir, &mut self.current, month)?.execute(
            "INSERT INTO audit_events
             (seq, at, action_id, event, tool, risk, decided_by, detail, prev_hash, hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                seq,
                entry.at,
                entry.action_id,
                entry.event,
                entry.tool,
                entry.risk,
                entry.decided_by,
                entry.detail,
                entry.prev_hash,
                hash
            ],
        )?;
        self.tip = Tip {
            seq: entry.seq,
            hash,
        };
        write_head(&self.dir, &self.tip)?;
        Ok(())
    }
}

/// O arquivo do mês. Se o relógio voltar, continua no mais novo, porque a
/// corrente segue a ordem dos arquivos.
fn connection_for<'a>(
    dir: &Path,
    current: &'a mut Option<(String, Connection)>,
    month: String,
) -> Result<&'a Connection, OpenAuditError> {
    let newest = months(dir)?.pop().unwrap_or_default().max(month);
    let reusable = current.take().filter(|(open, _)| *open == newest);
    let open = match reusable {
        Some(open) => open,
        None => {
            let connection = connect(dir, &newest)?;
            (newest, connection)
        }
    };
    Ok(&current.insert(open).1)
}

fn connect(dir: &Path, month: &str) -> Result<Connection, OpenAuditError> {
    let path = dir.join(format!("{month}.db"));
    // Criado antes do SQLite, que usaria uma permissão mais aberta.
    private(&path)?;
    let connection = Connection::open(&path)?;
    connection.execute_batch("PRAGMA synchronous = FULL; PRAGMA trusted_schema = OFF;")?;
    connection.execute_batch(SCHEMA)?;
    Ok(connection)
}

/// Meses com arquivo, do mais antigo para o mais novo.
fn months(dir: &Path) -> io::Result<Vec<String>> {
    let mut months = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        if let Some(month) = name.to_str().and_then(|name| name.strip_suffix(".db"))
            && is_month(month)
        {
            months.push(month.to_owned());
        }
    }
    months.sort();
    Ok(months)
}

fn is_month(text: &str) -> bool {
    text.len() == 7
        && text.bytes().enumerate().all(|(index, byte)| match index {
            4 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn verify(connection: &Connection, before: &mut Tip, tip: &mut Tip) -> Result<(), OpenAuditError> {
    let mut statement = connection.prepare(
        "SELECT seq, at, action_id, event, tool, risk, decided_by, detail, prev_hash, hash
         FROM audit_events ORDER BY seq",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let next = verify_row(row, tip)?;
        *before = std::mem::replace(tip, next);
    }
    Ok(())
}

fn verify_row(row: &Row<'_>, previous: &Tip) -> Result<Tip, OpenAuditError> {
    let expected = previous.seq + 1;
    let broken = || OpenAuditError::Tampered(format!("o registro {expected} não confere"));
    let text = |index: usize| row.get::<_, String>(index).map_err(|_| broken());
    let seq = u64::try_from(row.get::<_, i64>(0)?).map_err(|_| broken())?;
    let (at, action_id, event, tool) = (text(1)?, text(2)?, text(3)?, text(4)?);
    let (risk, decided_by, detail, prev_hash) = (text(5)?, text(6)?, text(7)?, text(8)?);
    let hash = ChainEntry {
        seq,
        at: &at,
        action_id: &action_id,
        event: &event,
        tool: &tool,
        risk: &risk,
        decided_by: &decided_by,
        detail: &detail,
        prev_hash: &prev_hash,
    }
    .hash()
    .map_err(|_| broken())?;
    if seq != expected || prev_hash != previous.hash || hash != text(9)? {
        return Err(broken());
    }
    Ok(Tip { seq, hash })
}

impl Tip {
    fn genesis() -> Self {
        Self {
            seq: 0,
            hash: GENESIS_HASH.to_owned(),
        }
    }
}

fn read_head(dir: &Path) -> Result<Tip, OpenAuditError> {
    let text = match fs::read_to_string(dir.join("head")) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Tip::genesis()),
        Err(error) => return Err(error.into()),
    };
    text.trim_end()
        .split_once(' ')
        .and_then(|(seq, hash)| {
            Some(Tip {
                seq: seq.parse().ok()?,
                hash: hash.to_owned(),
            })
        })
        .ok_or_else(|| OpenAuditError::Tampered("o arquivo `head` está ilegível".to_owned()))
}

fn write_head(dir: &Path, tip: &Tip) -> io::Result<()> {
    let temporary = dir.join("head.tmp");
    let mut file = private(&temporary)?;
    file.set_len(0)?;
    file.write_all(format!("{} {}\n", tip.seq, tip.hash).as_bytes())?;
    file.sync_all()?;
    fs::rename(&temporary, dir.join("head"))?;
    File::open(dir)?.sync_all()
}

fn private(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    Ok(file)
}

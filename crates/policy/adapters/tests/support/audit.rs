use std::fs;
use std::path::{Path, PathBuf};

use jarvis_kernel::{ActionId, Risk, Timestamp};
use jarvis_policy_adapters::{OpenAuditError, SqliteAuditLog};
use jarvis_policy_core::{AuditEvent, AuditEventKind, AuditLog, DecidedBy};

// 2026-12-28 e 2027-01-02
pub const DECEMBER: Timestamp = Timestamp::from_millis(1_798_416_000_000);
pub const JANUARY: Timestamp = Timestamp::from_millis(1_798_848_000_000);

pub fn fresh_dir(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("audit_{test}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

pub fn event(at: Timestamp) -> AuditEvent {
    AuditEvent {
        at,
        action: ActionId::from_parts(at, [1; 10]),
        kind: AuditEventKind::Authorized,
        tool: "read_file".parse().unwrap(),
        risk: Risk::R3,
        decided_by: DecidedBy::User,
        detail: "{\"a\":1}".to_owned(),
    }
}

pub fn record(dir: &Path, times: &[Timestamp]) {
    let log = SqliteAuditLog::open(dir).unwrap();
    for at in times {
        log.append(&event(*at)).unwrap();
    }
}

/// Altera o banco como faria quem quer esconder algo: sem os gatilhos.
pub fn sql(dir: &Path, command: &str) {
    let connection = rusqlite::Connection::open(dir.join("2026-12.db")).unwrap();
    connection
        .execute_batch("DROP TRIGGER audit_no_update; DROP TRIGGER audit_no_delete;")
        .unwrap();
    assert!(connection.execute(command, []).unwrap() > 0);
}

pub fn is_tampered(dir: &Path) -> bool {
    matches!(SqliteAuditLog::open(dir), Err(OpenAuditError::Tampered(_)))
}

pub fn hash_of(dir: &Path, seq: i64) -> String {
    rusqlite::Connection::open(dir.join("2026-12.db"))
        .unwrap()
        .query_row(
            "SELECT hash FROM audit_events WHERE seq = ?1",
            [seq],
            |row| row.get(0),
        )
        .unwrap()
}

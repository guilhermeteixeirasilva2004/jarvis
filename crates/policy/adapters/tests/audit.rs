//! Auditoria em arquivos reais, com adulterações feitas por fora.

#[cfg(test)]
mod support {
    pub mod audit;
}

use std::fs;
use std::os::unix::fs::PermissionsExt;

use jarvis_policy_adapters::{OpenAuditError, SqliteAuditLog};
use jarvis_policy_core::{AuditLog, ChainEntry};
use support::audit::{DECEMBER, JANUARY, event, fresh_dir, hash_of, is_tampered, record, sql};

#[test]
fn records_survive_reopening_and_stay_private() {
    let dir = fresh_dir("reopen");
    record(&dir, &[DECEMBER, DECEMBER]);
    record(&dir, &[DECEMBER]);
    assert!(SqliteAuditLog::open(&dir).is_ok());
    assert!(
        fs::read_to_string(dir.join("head"))
            .unwrap()
            .starts_with("3 ")
    );
    let mode = |name: &str| fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(""), 0o700);
    assert_eq!((mode("2026-12.db"), mode("head")), (0o600, 0o600));
}

#[test]
fn the_chain_crosses_months_even_if_the_clock_goes_back() {
    let dir = fresh_dir("months");
    record(&dir, &[DECEMBER, JANUARY, DECEMBER]);
    assert!(SqliteAuditLog::open(&dir).is_ok());
    let count = |month: &str| -> i64 {
        rusqlite::Connection::open(dir.join(month))
            .unwrap()
            .query_row("SELECT count(*) FROM audit_events", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!((count("2026-12.db"), count("2027-01.db")), (1, 2));
}

#[test]
fn the_table_refuses_changes_and_deletions() {
    let dir = fresh_dir("append_only");
    record(&dir, &[DECEMBER]);
    let connection = rusqlite::Connection::open(dir.join("2026-12.db")).unwrap();
    for command in [
        "UPDATE audit_events SET risk = 'R0'",
        "DELETE FROM audit_events",
    ] {
        let error = connection.execute(command, []).unwrap_err();
        assert!(error.to_string().contains("append-only"));
    }
}

#[test]
fn any_tampering_is_detected() {
    let changes = [
        ("campo", "UPDATE audit_events SET risk = 'R0' WHERE seq = 2"),
        (
            "detalhe",
            "UPDATE audit_events SET detail = '{}' WHERE seq = 3",
        ),
        ("hash", "UPDATE audit_events SET hash = 'x' WHERE seq = 3"),
        ("meio", "DELETE FROM audit_events WHERE seq = 2"),
        ("inicio", "DELETE FROM audit_events WHERE seq = 1"),
        ("fim", "DELETE FROM audit_events WHERE seq = 3"),
        ("tudo", "DELETE FROM audit_events"),
        ("numero", "UPDATE audit_events SET seq = 9 WHERE seq = 3"),
    ];
    for (name, command) in changes {
        let dir = fresh_dir(&format!("tamper_{name}"));
        record(&dir, &[DECEMBER; 3]);
        sql(&dir, command);
        assert!(is_tampered(&dir), "{name}");
    }
}

#[test]
fn recalculating_the_hash_of_a_changed_record_is_not_enough() {
    let dir = fresh_dir("tamper_rehash");
    record(&dir, &[DECEMBER; 3]);
    let event = event(DECEMBER);
    let (at, action_id) = (event.at.to_string(), event.action.to_string());
    let prev_hash = hash_of(&dir, 1);
    let forged = ChainEntry {
        seq: 2,
        at: &at,
        action_id: &action_id,
        event: "authorized",
        tool: "read_file",
        risk: "R0",
        decided_by: "user",
        detail: &event.detail,
        prev_hash: &prev_hash,
    };
    let hash = forged.hash().unwrap();
    sql(
        &dir,
        &format!("UPDATE audit_events SET risk = 'R0', hash = '{hash}' WHERE seq = 2"),
    );
    assert!(is_tampered(&dir));
}

#[test]
fn a_missing_month_or_head_is_detected() {
    for missing in ["2026-12.db", "2027-01.db", "head"] {
        let dir = fresh_dir(&format!("missing_{missing}"));
        record(&dir, &[DECEMBER, DECEMBER, JANUARY, JANUARY]);
        fs::remove_file(dir.join(missing)).unwrap();
        assert!(is_tampered(&dir), "{missing}");
    }
}

#[test]
fn a_crash_before_updating_the_head_is_recovered() {
    let dir = fresh_dir("crash");
    record(&dir, &[DECEMBER]);
    let head = fs::read_to_string(dir.join("head")).unwrap();
    record(&dir, &[DECEMBER]);
    fs::write(dir.join("head"), &head).unwrap();
    assert!(SqliteAuditLog::open(&dir).is_ok());
    assert!(
        fs::read_to_string(dir.join("head"))
            .unwrap()
            .starts_with("2 ")
    );

    // Dois registros de diferença já não é uma queda.
    record(&dir, &[DECEMBER]);
    fs::write(dir.join("head"), &head).unwrap();
    assert!(is_tampered(&dir));
}

#[test]
fn only_one_process_writes_at_a_time() {
    let dir = fresh_dir("lock");
    let _open = SqliteAuditLog::open(&dir).unwrap();
    assert!(matches!(
        SqliteAuditLog::open(&dir),
        Err(OpenAuditError::InUse)
    ));
}

#[test]
fn a_write_failure_is_an_error() {
    let dir = fresh_dir("failure");
    let log = SqliteAuditLog::open(&dir).unwrap();
    // Uma pasta no lugar do arquivo temporário impede atualizar o `head`.
    fs::create_dir(dir.join("head.tmp")).unwrap();
    assert!(log.append(&event(DECEMBER)).is_err());
}

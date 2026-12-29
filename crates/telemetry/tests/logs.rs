//! Usa arquivos reais, em uma pasta própria por teste.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use jarvis_kernel::{ManualClock, Timestamp};
use jarvis_telemetry::{Level, LogFile, json_subscriber};

// 2026-12-28T23:59:59Z
const LATE_NIGHT: Timestamp = Timestamp::from_millis(1_798_502_399_000);

use support::{fresh_dir, mode, names};

#[cfg(test)]
mod support {
    use super::*;

    pub fn fresh_dir(test: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("logs_{test}"));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    pub fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    pub fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn files_are_private_even_if_they_were_not_before() {
    let dir = fresh_dir("private");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    let path = dir.join("jarvis-2026-12-28.jsonl");
    fs::write(&path, "antes\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

    let mut log = LogFile::open(&dir, Arc::new(ManualClock::new(LATE_NIGHT))).unwrap();
    log.write_all(b"depois\n").unwrap();

    assert_eq!((mode(&dir), mode(&path)), (0o700, 0o600));
    assert_eq!(fs::read_to_string(&path).unwrap(), "antes\ndepois\n");
}

#[test]
fn a_new_day_starts_a_new_private_file() {
    let dir = fresh_dir("new_day");
    let clock = Arc::new(ManualClock::new(LATE_NIGHT));
    let mut log = LogFile::open(&dir, clock.clone()).unwrap();
    log.write_all(b"um").unwrap();
    clock.advance(Duration::from_secs(1));
    log.write_all(b"dois").unwrap();

    let next = dir.join("jarvis-2026-12-29.jsonl");
    assert_eq!(
        fs::read_to_string(dir.join("jarvis-2026-12-28.jsonl")).unwrap(),
        "um"
    );
    assert_eq!(fs::read_to_string(&next).unwrap(), "dois");
    assert_eq!(mode(&next), 0o600);
}

#[test]
fn opening_removes_only_our_expired_logs() {
    let dir = fresh_dir("retention");
    fs::create_dir_all(&dir).unwrap();
    for name in [
        "jarvis-2025-01-01.jsonl",
        "jarvis-2026-12-14.jsonl",
        "jarvis-2026-12-15.jsonl",
        "jarvis-0000-00-0x.jsonl",
        "anotacoes-2020-01-01.txt",
    ] {
        fs::write(dir.join(name), "").unwrap();
    }
    LogFile::open(&dir, Arc::new(ManualClock::new(LATE_NIGHT))).unwrap();
    assert_eq!(
        names(&dir),
        [
            "anotacoes-2020-01-01.txt",
            "jarvis-0000-00-0x.jsonl",
            "jarvis-2026-12-15.jsonl",
            "jarvis-2026-12-28.jsonl",
        ]
    );
}

#[test]
fn failure_to_switch_day_is_an_error_and_recovers() {
    let dir = fresh_dir("failure");
    let clock = Arc::new(ManualClock::new(LATE_NIGHT));
    let mut log = LogFile::open(&dir, clock.clone()).unwrap();
    // Uma pasta com o nome do próximo arquivo impede a criação dele.
    let blocker = dir.join("jarvis-2026-12-29.jsonl");
    fs::create_dir(&blocker).unwrap();
    clock.advance(Duration::from_secs(1));
    assert!(log.write_all(b"x").is_err());

    fs::remove_dir(&blocker).unwrap();
    log.write_all(b"y").unwrap();
    assert_eq!(fs::read_to_string(&blocker).unwrap(), "y");
}

#[test]
fn events_become_json_lines_with_clock_time_and_spans() {
    let dir = fresh_dir("json");
    let clock = Arc::new(ManualClock::new(LATE_NIGHT));
    let log = LogFile::open(&dir, clock.clone()).unwrap();
    tracing::subscriber::with_default(json_subscriber(log, clock, Level::INFO), || {
        let _task = tracing::info_span!("task", task_id = "t1").entered();
        tracing::info!(steps = 3, "linha 1\nlinha 2");
        tracing::debug!("abaixo do nível, não aparece");
    });

    let text = fs::read_to_string(dir.join("jarvis-2026-12-28.jsonl")).unwrap();
    assert_eq!(text.lines().count(), 1);
    let event: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(event["timestamp"], "2026-12-28T23:59:59.000Z");
    assert_eq!(event["level"], "INFO");
    assert_eq!(event["fields"]["message"], "linha 1\nlinha 2");
    assert_eq!(event["fields"]["steps"], 3);
    assert_eq!(event["spans"][0]["task_id"], "t1");
}

use std::fs;
use std::path::{Path, PathBuf};

use jarvis_kernel::Timestamp;
use jarvis_memory_adapters::{NOTES_SCHEMA, SqliteMemoryStore};
use jarvis_memory_core::{MemoryStore, NewNote, NoteText, Source};
use rusqlite::Connection;

pub struct Database(PathBuf);

impl Database {
    pub fn new(test: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notes_{test}.db"));
        let _ = fs::remove_file(&path);
        let database = Self(path);
        database.sql(NOTES_SCHEMA);
        database
    }

    pub fn store(&self) -> SqliteMemoryStore {
        SqliteMemoryStore::open(&self.0).unwrap()
    }

    pub fn save(&self, text: &str, project: Option<&str>) -> i64 {
        let note = NewNote {
            project: project.map(str::to_owned),
            text: NoteText::parse(text).unwrap(),
            source: Source::Agent,
            at: Timestamp::from_millis(1_798_416_000_000),
        };
        self.store().save(&note).unwrap()
    }

    pub fn sql(&self, command: &str) {
        Connection::open(&self.0)
            .unwrap()
            .execute_batch(command)
            .unwrap();
    }

    pub fn has_bytes(&self, text: &str) -> bool {
        let content = fs::read(&self.0).unwrap();
        content
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    }
}

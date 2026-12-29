use std::path::Path;
use std::time::{Duration, Instant};

use nexus_memory_core::{MemoryError, MemoryStore, NewNote, Note, NoteText};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Params, Row, params};

/// Tabelas deste módulo: `docs/DADOS.md`, seção 2. Quem aplica é o `app`.
pub const NOTES_SCHEMA: &str = r#"
CREATE TABLE memory_notes (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  project     TEXT,
  body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 500),
  source      TEXT NOT NULL CHECK (source IN ('user','agent')),
  created_at  TEXT NOT NULL
) STRICT;

CREATE VIRTUAL TABLE memory_notes_fts USING fts5(
  body, content='memory_notes', content_rowid='id',
  tokenize="unicode61 remove_diacritics 2"
);
-- Sem isto, a busca guardaria o texto de notas apagadas.
INSERT INTO memory_notes_fts(memory_notes_fts, rank) VALUES ('secure-delete', 1);

CREATE TRIGGER memory_notes_ai AFTER INSERT ON memory_notes BEGIN
  INSERT INTO memory_notes_fts(rowid, body) VALUES (new.id, new.body);
END;
CREATE TRIGGER memory_notes_ad AFTER DELETE ON memory_notes BEGIN
  INSERT INTO memory_notes_fts(memory_notes_fts, rowid, body) VALUES ('delete', old.id, old.body);
END;
CREATE TRIGGER memory_notes_au AFTER UPDATE ON memory_notes BEGIN
  INSERT INTO memory_notes_fts(memory_notes_fts, rowid, body) VALUES ('delete', old.id, old.body);
  INSERT INTO memory_notes_fts(rowid, body) VALUES (new.id, new.body);
END;
"#;

/// Palavras do pedido usadas na busca, e o tamanho mínimo de cada uma.
const MAX_WORDS: usize = 32;
const MIN_LETTERS: usize = 3;

pub struct SqliteMemoryStore(Connection);

fn failed(error: rusqlite::Error) -> MemoryError {
    MemoryError(error.to_string())
}

fn timed<T>(
    operation: &'static str,
    run: impl FnOnce() -> rusqlite::Result<T>,
) -> Result<T, MemoryError> {
    let started = Instant::now();
    let result = run();
    metrics::histogram!("nexus_db_query_duration_seconds", "operation" => operation)
        .record(started.elapsed().as_secs_f64());
    result.map_err(failed)
}

impl SqliteMemoryStore {
    /// O banco já precisa existir, com as tabelas criadas.
    pub fn open(path: &Path) -> Result<Self, MemoryError> {
        let connection =
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(failed)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(failed)?;
        connection
            .execute_batch(
                "PRAGMA synchronous = FULL;
                 PRAGMA secure_delete = ON;",
            )
            .map_err(failed)?;
        Ok(Self(connection))
    }

    fn notes(&self, query: &str, params: impl Params) -> rusqlite::Result<Vec<Note>> {
        let mut statement = self.0.prepare(query)?;
        let rows = statement.query_map(params, read_note)?;
        rows.collect()
    }
}

fn read_note(row: &Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get("id")?,
        project: row.get("project")?,
        text: row.get("body")?,
        source: row.get("source")?,
        created_at: row.get("created_at")?,
    })
}

/// O pedido é texto livre: cada palavra vai entre aspas, para nada nele ser
/// lido como comando da busca. `None` se não sobrar nenhuma.
fn match_any_word(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= MIN_LETTERS)
        .take(MAX_WORDS)
        .map(|word| {
            // "testes" também acha "teste", e vice-versa.
            let stem = word
                .strip_suffix('s')
                .filter(|stem| stem.chars().count() >= MIN_LETTERS);
            format!("\"{}\"*", stem.unwrap_or(word))
        })
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

impl MemoryStore for SqliteMemoryStore {
    fn save(&self, note: &NewNote) -> Result<i64, MemoryError> {
        timed("save_note", || {
            let existing = self
                .0
                .query_row(
                    "SELECT id FROM memory_notes WHERE body = ?1 AND project IS ?2",
                    params![note.text.as_str(), note.project],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(id) = existing {
                return Ok(id);
            }
            self.0.query_row(
                "INSERT INTO memory_notes (project, body, source, created_at)
                 VALUES (?1, ?2, ?3, ?4) RETURNING id",
                params![
                    note.project,
                    note.text.as_str(),
                    note.source.as_str(),
                    note.at.to_string()
                ],
                |row| row.get(0),
            )
        })
    }

    fn search(&self, text: &str, project: &str, limit: u32) -> Result<Vec<Note>, MemoryError> {
        let Some(words) = match_any_word(text) else {
            return Ok(vec![]);
        };
        timed("search_notes", || {
            self.notes(
                "SELECT note.* FROM memory_notes_fts
                 JOIN memory_notes AS note ON note.id = memory_notes_fts.rowid
                 WHERE memory_notes_fts MATCH ?1 AND (note.project = ?2 OR note.project IS NULL)
                 ORDER BY memory_notes_fts.rank, note.id DESC LIMIT ?3",
                params![words, project, limit],
            )
        })
    }

    fn recent(&self, project: &str, limit: u32) -> Result<Vec<Note>, MemoryError> {
        timed("recent_notes", || {
            self.notes(
                "SELECT * FROM memory_notes WHERE project = ?1 OR project IS NULL
                 ORDER BY id DESC LIMIT ?2",
                params![project, limit],
            )
        })
    }

    fn about_user(&self, limit: u32) -> Result<Vec<Note>, MemoryError> {
        timed("user_notes", || {
            self.notes(
                "SELECT * FROM memory_notes WHERE project IS NULL ORDER BY id DESC LIMIT ?1",
                [limit],
            )
        })
    }

    fn list(&self) -> Result<Vec<Note>, MemoryError> {
        timed("list_notes", || {
            self.notes("SELECT * FROM memory_notes ORDER BY project, id", [])
        })
    }

    fn correct(&self, id: i64, text: &NoteText) -> Result<bool, MemoryError> {
        // Quem corrige é o usuário, e a nota passa a ser dele.
        timed("correct_note", || {
            self.0.execute(
                "UPDATE memory_notes SET body = ?2, source = 'user' WHERE id = ?1",
                params![id, text.as_str()],
            )
        })
        .map(|changed| changed == 1)
    }

    fn delete(&self, id: i64) -> Result<bool, MemoryError> {
        timed("delete_note", || {
            self.0
                .execute("DELETE FROM memory_notes WHERE id = ?1", [id])
        })
        .map(|changed| changed == 1)
    }
}

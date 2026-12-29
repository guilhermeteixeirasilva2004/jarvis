use crate::{NewNote, Note, NoteText};

/// Quantas notas entram no contexto de um pedido.
pub const MAX_IN_CONTEXT: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the notes could not be read or saved: {0}")]
pub struct MemoryError(pub String);

/// `search` e `recent` devolvem só notas do projeto dado e as globais.
pub trait MemoryStore {
    /// Devolve o número da nota. Texto que o projeto já tem não é repetido.
    fn save(&self, note: &NewNote) -> Result<i64, MemoryError>;

    /// As que têm palavras de `text`, da que mais combina para a que menos.
    fn search(&self, text: &str, project: &str, limit: u32) -> Result<Vec<Note>, MemoryError>;

    /// Da mais nova para a mais antiga.
    fn recent(&self, project: &str, limit: u32) -> Result<Vec<Note>, MemoryError>;

    /// Todas, de todos os projetos.
    fn list(&self) -> Result<Vec<Note>, MemoryError>;

    /// `false` se a nota não existe.
    fn correct(&self, id: i64, text: &NoteText) -> Result<bool, MemoryError>;

    /// `false` se a nota não existe.
    fn delete(&self, id: i64) -> Result<bool, MemoryError>;
}

/// Notas para um pedido: primeiro as que combinam com ele, depois as mais
/// recentes. Só por palavras, "responda curto" quase nunca apareceria.
pub fn relevant(
    store: &dyn MemoryStore,
    request: &str,
    project: &str,
) -> Result<Vec<Note>, MemoryError> {
    let mut notes = store.search(request, project, MAX_IN_CONTEXT)?;
    let matched = notes.len();
    for note in store.recent(project, MAX_IN_CONTEXT)? {
        if notes.iter().all(|kept| kept.id != note.id) {
            notes.push(note);
        }
    }
    notes.truncate(usize::try_from(MAX_IN_CONTEXT).unwrap_or(usize::MAX));
    let count = |how: &'static str, notes: usize| {
        metrics::counter!("jarvis_memory_notes_used_total", "how" => how)
            .increment(u64::try_from(notes).unwrap_or(u64::MAX));
    };
    count("matched", matched);
    count("recent", notes.len().saturating_sub(matched));
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed {
        found: Vec<i64>,
        recent: Vec<i64>,
    }

    fn notes(ids: &[i64], limit: u32) -> Vec<Note> {
        ids.iter()
            .take(usize::try_from(limit).unwrap())
            .map(|id| Note {
                id: *id,
                project: None,
                text: id.to_string(),
                source: "user".to_owned(),
                created_at: String::new(),
            })
            .collect()
    }

    impl MemoryStore for Fixed {
        fn save(&self, _: &NewNote) -> Result<i64, MemoryError> {
            Err(MemoryError(String::new()))
        }
        fn search(&self, _: &str, _: &str, limit: u32) -> Result<Vec<Note>, MemoryError> {
            Ok(notes(&self.found, limit))
        }
        fn recent(&self, _: &str, limit: u32) -> Result<Vec<Note>, MemoryError> {
            Ok(notes(&self.recent, limit))
        }
        fn list(&self) -> Result<Vec<Note>, MemoryError> {
            Ok(vec![])
        }
        fn correct(&self, _: i64, _: &NoteText) -> Result<bool, MemoryError> {
            Ok(false)
        }
        fn delete(&self, _: i64) -> Result<bool, MemoryError> {
            Ok(false)
        }
    }

    #[test]
    fn matches_come_first_and_recent_notes_fill_up_to_five() {
        for (found, recent, expected) in [
            (vec![], vec![], vec![]),
            (vec![], vec![9, 8], vec![9, 8]),
            (vec![3, 1], vec![9, 3, 8, 7, 6], vec![3, 1, 9, 8, 7]),
            (vec![1, 2, 3, 4, 5, 6], vec![9], vec![1, 2, 3, 4, 5]),
        ] {
            let store = Fixed { found, recent };
            let ids: Vec<i64> = relevant(&store, "x", "/p")
                .unwrap()
                .iter()
                .map(|note| note.id)
                .collect();
            assert_eq!(ids, expected);
        }
    }
}

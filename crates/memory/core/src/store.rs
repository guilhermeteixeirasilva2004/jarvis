use crate::{NewNote, Note, NoteText};

/// Quantas notas entram no contexto de um pedido.
pub const MAX_IN_CONTEXT: u32 = 5;
/// Fora as notas sobre o usuário, que servem para qualquer pedido.
pub const MAX_ABOUT_USER: u32 = 10;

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

    /// Só as globais, da mais nova para a mais antiga.
    fn about_user(&self, limit: u32) -> Result<Vec<Note>, MemoryError>;

    /// Todas, de todos os projetos.
    fn list(&self) -> Result<Vec<Note>, MemoryError>;

    /// `false` se a nota não existe.
    fn correct(&self, id: i64, text: &NoteText) -> Result<bool, MemoryError>;

    /// `false` se a nota não existe.
    fn delete(&self, id: i64) -> Result<bool, MemoryError>;
}

/// Notas para um pedido: as sobre o usuário, as que combinam com ele e as mais
/// recentes. Só por palavras, "responda curto" quase nunca apareceria.
pub fn relevant(
    store: &dyn MemoryStore,
    request: &str,
    project: &str,
) -> Result<Vec<Note>, MemoryError> {
    let mut notes = store.about_user(MAX_ABOUT_USER)?;
    let about_user = notes.len();
    // As duas buscas também trazem notas globais; pedir a mais compensa as repetidas.
    let wanted = MAX_IN_CONTEXT + MAX_ABOUT_USER;
    let limit = about_user + usize::try_from(MAX_IN_CONTEXT).unwrap_or(usize::MAX);
    let mut add = |found: Vec<Note>| {
        for note in found {
            if notes.len() < limit && notes.iter().all(|kept| kept.id != note.id) {
                notes.push(note);
            }
        }
        notes.len()
    };
    let matched = add(store.search(request, project, wanted)?) - about_user;
    add(store.recent(project, wanted)?);
    let count = |how: &'static str, notes: usize| {
        metrics::counter!("nexus_memory_notes_used_total", "how" => how)
            .increment(u64::try_from(notes).unwrap_or(u64::MAX));
    };
    count("about_user", about_user);
    count("matched", matched);
    count("recent", notes.len() - about_user - matched);
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed {
        about_user: Vec<i64>,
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
        fn about_user(&self, limit: u32) -> Result<Vec<Note>, MemoryError> {
            Ok(notes(&self.about_user, limit))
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
    fn notes_about_the_user_always_come_and_five_others_join_them() {
        for (about_user, found, recent, expected) in [
            (vec![], vec![], vec![], vec![]),
            (vec![], vec![], vec![9, 8], vec![9, 8]),
            (vec![], vec![3, 1], vec![9, 3, 8, 7, 6], vec![3, 1, 9, 8, 7]),
            (vec![], vec![1, 2, 3, 4, 5, 6], vec![9], vec![1, 2, 3, 4, 5]),
            (
                vec![20, 21],
                vec![21, 1],
                vec![20, 9, 8, 7, 6, 5],
                vec![20, 21, 1, 9, 8, 7, 6],
            ),
        ] {
            let store = Fixed {
                about_user,
                found,
                recent,
            };
            let ids: Vec<i64> = relevant(&store, "x", "/p")
                .unwrap()
                .iter()
                .map(|note| note.id)
                .collect();
            assert_eq!(ids, expected);
        }
    }
}

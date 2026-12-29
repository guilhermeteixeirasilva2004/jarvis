//! Notas de longo prazo: `PROJETO.md`, seção 14.3. Sem E/S.

mod note;
mod secret;
mod store;

pub use note::{MAX_CHARS, NewNote, Note, NoteError, NoteText, Source};
pub use secret::{holds_key, looks_like_secret};
pub use store::{MAX_ABOUT_USER, MAX_IN_CONTEXT, MemoryError, MemoryStore, relevant};

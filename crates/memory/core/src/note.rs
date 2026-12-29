use std::fmt;

use jarvis_kernel::Timestamp;

use crate::secret::looks_like_secret;

pub const MAX_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoteError {
    #[error("the note is empty")]
    Empty,
    #[error("the note is longer than 500 characters; keep one short fact")]
    TooLong,
    #[error("the note has control characters")]
    Control,
    #[error("the note looks like it has a password, key or token; secrets are never saved")]
    Secret,
}

/// Texto que pode virar nota: curto, em uma linha só e sem cara de segredo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteText(String);

impl NoteText {
    pub fn parse(text: &str) -> Result<Self, NoteError> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Err(NoteError::Empty);
        }
        if text.chars().count() > MAX_CHARS {
            return Err(NoteError::TooLong);
        }
        if text.chars().any(char::is_control) {
            return Err(NoteError::Control);
        }
        if looks_like_secret(&text) {
            return Err(NoteError::Secret);
        }
        Ok(Self(text))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NoteText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Quem escreveu o texto. Nota do agente só existe depois de aprovada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    User,
    Agent,
}

impl Source {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    /// Pasta do projeto. `None` vale para todos.
    pub project: Option<String>,
    pub text: NoteText,
    pub source: Source,
    pub at: Timestamp,
}

/// Nota como está salva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub project: Option<String>,
    pub text: String,
    pub source: String,
    pub created_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_one_short_line() {
        assert_eq!(NoteText::parse("  a\n\tb ").unwrap().as_str(), "a b");
        assert_eq!(NoteText::parse(" \n"), Err(NoteError::Empty));
        assert_eq!(NoteText::parse("a\u{1b}[2J"), Err(NoteError::Control));
        // Conta letras, e não bytes, como o banco.
        assert!(NoteText::parse(&"é".repeat(MAX_CHARS)).is_ok());
        assert_eq!(
            NoteText::parse(&"é".repeat(MAX_CHARS + 1)),
            Err(NoteError::TooLong)
        );
        assert_eq!(NoteText::parse("senha: abc"), Err(NoteError::Secret));
    }
}

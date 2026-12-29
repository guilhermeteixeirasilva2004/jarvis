//! `jarvisd notas`: ver, criar, corrigir e apagar notas.

use std::io::{self, Write};
use std::path::Path;

use jarvis_kernel::Clock;
use jarvis_memory_core::{MemoryError, MemoryStore, NewNote, NoteError, NoteText, Source};
use jarvis_policy_core::escape_for_terminal;

pub const USAGE: &str = "uso:
  jarvisd notas listar
  jarvisd notas criar [--global] <texto>
  jarvisd notas corrigir <número> <texto>
  jarvisd notas apagar <número>
Sem --global, a nota vale para o projeto da pasta atual.";

#[derive(Debug, thiserror::Error)]
pub enum NotesError {
    #[error("{USAGE}")]
    Usage,
    #[error("a nota não serve: {}", reason(*.0))]
    Text(#[from] NoteError),
    #[error("a pasta pessoal não é um projeto; entre na pasta dele ou use --global")]
    NotAProject,
    #[error("não existe nota {0}")]
    Missing(i64),
    #[error("falha no banco de notas: {0}")]
    Store(#[from] MemoryError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

const fn reason(error: NoteError) -> &'static str {
    match error {
        NoteError::Empty => "está vazia",
        NoteError::TooLong => "passa de 500 letras",
        NoteError::Control => "tem caracteres de controle",
        NoteError::Secret => "parece ter uma senha, chave ou token, e segredo nunca vira nota",
    }
}

/// `directory` é a pasta atual, e `home`, a pessoal; as duas já canônicas.
pub struct Notes<'a> {
    pub store: &'a dyn MemoryStore,
    pub clock: &'a dyn Clock,
    pub directory: &'a Path,
    pub home: &'a Path,
}

impl Notes<'_> {
    pub fn run(&self, arguments: &[&str], output: &mut dyn Write) -> Result<(), NotesError> {
        match arguments {
            ["listar"] => self.list(output),
            ["criar", "--global", text @ ..] => self.create(None, text, output),
            ["criar", text @ ..] => self.create(Some(self.project()?), text, output),
            ["corrigir", id, text @ ..] => {
                let id = number(id)?;
                let found = self.store.correct(id, &joined(text)?)?;
                done(found, id, "corrigida", output)
            }
            ["apagar", id] => {
                let id = number(id)?;
                done(self.store.delete(id)?, id, "apagada", output)
            }
            _ => Err(NotesError::Usage),
        }
    }

    fn project(&self) -> Result<String, NotesError> {
        if self.home.starts_with(self.directory) {
            return Err(NotesError::NotAProject);
        }
        let directory = self.directory.to_str();
        Ok(directory
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidFilename))?
            .to_owned())
    }

    fn create(
        &self,
        project: Option<String>,
        text: &[&str],
        output: &mut dyn Write,
    ) -> Result<(), NotesError> {
        let place = shown_project(project.as_deref());
        let id = self.store.save(&NewNote {
            project,
            text: joined(text)?,
            source: Source::User,
            at: self.clock.now(),
        })?;
        writeln!(output, "nota {id} guardada ({place})")?;
        Ok(())
    }

    fn list(&self, output: &mut dyn Write) -> Result<(), NotesError> {
        let notes = self.store.list()?;
        if notes.is_empty() {
            writeln!(output, "nenhuma nota")?;
        }
        for note in notes {
            let author = if note.source == Source::User.as_str() {
                "você"
            } else {
                "Jarvis"
            };
            let day: String = note.created_at.chars().take(10).collect();
            writeln!(
                output,
                "{}  {day}  {author}  {}\n    {}",
                note.id,
                shown_project(note.project.as_deref()),
                escape_for_terminal(&note.text)
            )?;
        }
        Ok(())
    }
}

fn shown_project(project: Option<&str>) -> String {
    project.map_or_else(|| "todos os projetos".to_owned(), escape_for_terminal)
}

fn number(text: &str) -> Result<i64, NotesError> {
    text.parse().map_err(|_| NotesError::Usage)
}

fn joined(words: &[&str]) -> Result<NoteText, NotesError> {
    // Uma opção escrita errado não pode virar parte da nota.
    if words.is_empty() || words.first().is_some_and(|word| word.starts_with("--")) {
        return Err(NotesError::Usage);
    }
    Ok(NoteText::parse(&words.join(" "))?)
}

fn done(found: bool, id: i64, what: &str, output: &mut dyn Write) -> Result<(), NotesError> {
    if !found {
        return Err(NotesError::Missing(id));
    }
    writeln!(output, "nota {id} {what}")?;
    Ok(())
}

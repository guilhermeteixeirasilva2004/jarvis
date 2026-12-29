//! Uma mensagem JSON por linha, nos dois sentidos.

use nexus_kernel::FileChange;
use nexus_policy_core::Answer;
use serde::{Deserialize, Serialize};

/// Muda quando uma interface antiga deixaria de entender o `nexusd`.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Escolhe o projeto. Sem `session`, começa uma conversa nova.
    Open {
        project: String,
        #[serde(default)]
        session: Option<String>,
    },
    /// Pede as conversas deste projeto.
    Sessions {},
    /// Apaga uma conversa deste projeto.
    DeleteSession {
        session: String,
    },
    /// O resultado de uma tarefa desta conversa serviu?
    Rate {
        task: String,
        helped: bool,
    },
    /// Guarda a lição, como o usuário a deixou.
    SaveLesson {
        text: String,
    },
    Ask {
        text: String,
    },
    Decide {
        id: u64,
        answer: Choice,
    },
    Cancel {},
    /// Mostra o que voltaria.
    Undo {},
    /// Desfaz exatamente o que foi mostrado.
    ConfirmUndo {},
    /// Encerra o `nexusd`.
    Quit {},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Yes,
    No,
    Stop,
}

impl From<Choice> for Answer {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::Yes => Self::Yes,
            Choice::No => Self::No,
            Choice::Stop => Self::Stop,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedFile<'a> {
    path: &'a str,
    added: usize,
    removed: usize,
    diff: &'a str,
}

impl<'a> From<&'a FileChange> for ChangedFile<'a> {
    fn from(change: &'a FileChange) -> Self {
        Self {
            path: &change.path,
            added: change.added,
            removed: change.removed,
            diff: &change.diff,
        }
    }
}

/// Textos do modelo, de arquivos e de programas já vêm com os caracteres
/// invisíveis à mostra.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event<'a> {
    Hello {
        version: u32,
        model: &'a str,
        window_tokens: u32,
    },
    /// Outra janela já está conversando.
    Busy,
    Ready {
        project: &'a str,
        /// Por que nenhum programa vai rodar.
        no_commands: Option<String>,
        /// Avisos sobre os servidores externos.
        notices: &'a [String],
        session: String,
        /// Os pedidos anteriores, quando a conversa foi retomada.
        history: Vec<PastRequest>,
    },
    Sessions {
        all: Vec<SessionItem>,
    },
    Started,
    /// Uma resposta do modelo começou; a tentativa anterior não vale mais.
    Thinking,
    Answer {
        text: String,
    },
    Tool {
        text: String,
    },
    Written {
        tokens_per_second: Option<f64>,
    },
    Step {
        number: u32,
        status: &'static str,
        seconds: f64,
        detail: Option<String>,
    },
    Changed {
        created: Vec<String>,
        modified: Vec<String>,
        deleted: Vec<String>,
        restored: Vec<String>,
    },
    Permission {
        id: u64,
        risk: &'static str,
        why: &'static str,
        tool: &'a str,
        effects: &'a [String],
        /// O que muda em cada arquivo de um commit.
        files: Vec<ChangedFile<'a>>,
        arguments: String,
        undo: &'static str,
    },
    /// Não adianta mais responder.
    PermissionClosed {
        id: u64,
    },
    Finished {
        /// Para dizer depois se serviu. `None` se não chegou a haver tarefa.
        task: Option<String>,
        /// O que os sinais indicam, até o usuário dizer.
        guess: Option<bool>,
        answer: Option<String>,
        stopped: Option<&'static str>,
        /// Mudou código e não rodou nada depois.
        untested: bool,
    },
    /// Resposta a uma avaliação. `None` se não há lição a propor.
    Lesson {
        task: String,
        text: Option<String>,
    },
    LessonSaved,
    UndoPreview {
        title: String,
        when: String,
        interrupted: bool,
        steps: Vec<UndoItem>,
    },
    NothingToUndo,
    /// O que não voltou.
    Undone {
        left: Vec<UndoItem>,
    },
    Error {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PastRequest {
    pub task: String,
    /// O que o usuário disse do resultado, e o palpite enquanto ele não diz.
    pub helped: Option<bool>,
    pub guess: Option<bool>,
    pub request: String,
    /// `None` se a tarefa não chegou ao fim.
    pub answer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionItem {
    pub id: String,
    pub title: String,
    pub last_used: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UndoItem {
    pub path: String,
    pub deletes: bool,
    pub problem: Option<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_read_strictly() {
        let read = |text| serde_json::from_str::<Request>(text).ok();
        assert_eq!(
            read(r#"{"type":"decide","id":3,"answer":"yes"}"#),
            Some(Request::Decide {
                id: 3,
                answer: Choice::Yes
            })
        );
        assert_eq!(read(r#"{"type":"cancel"}"#), Some(Request::Cancel {}));
        for wrong in [
            r#"{"type":"decide","id":3,"answer":"sim"}"#,
            r#"{"type":"decide","answer":"yes"}"#,
            r#"{"type":"cancel","all":true}"#,
            r#"{"type":"ask","text":"oi","risk":"R0"}"#,
            r#"{"type":"approve_all"}"#,
            "",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn events_fit_in_one_line() {
        let text = serde_json::to_string(&Event::Answer {
            text: "a\nb".to_owned(),
        })
        .unwrap();
        assert_eq!(text, r#"{"type":"answer","text":"a\nb"}"#);
    }
}

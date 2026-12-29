//! Uma mensagem JSON por linha, nos dois sentidos.

use jarvis_policy_core::Answer;
use serde::{Deserialize, Serialize};

/// Muda quando uma interface antiga deixaria de entender o `jarvisd`.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Escolhe o projeto. Começa uma sessão nova.
    Open {
        project: String,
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
    /// Encerra o `jarvisd`.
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
        arguments: String,
        undo: &'static str,
    },
    /// Não adianta mais responder.
    PermissionClosed {
        id: u64,
    },
    Finished {
        answer: Option<String>,
        stopped: Option<&'static str>,
    },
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

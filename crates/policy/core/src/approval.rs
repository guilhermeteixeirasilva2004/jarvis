use std::fmt::Write;

use nexus_kernel::{Effect, Risk, ToolName};

/// A ação real, nunca a explicação do modelo sobre ela.
#[derive(Debug, Clone, Copy)]
pub struct ApprovalRequest<'a> {
    pub tool: &'a ToolName,
    pub risk: Risk,
    pub arguments: &'a str,
    /// O que será tocado, com caminhos absolutos. Já pronto para o terminal.
    pub effects: &'a [String],
    pub undo: Undo,
}

/// O que dá para fazer depois, se a resposta tiver sido um engano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undo {
    /// A ação só lê.
    NotNeeded,
    DeleteNote,
    /// Os arquivos do projeto voltam; o que saiu dele, não.
    RestoreFiles,
    Impossible,
}

impl Undo {
    pub(crate) fn of(effects: &[Effect]) -> Self {
        if effects
            .iter()
            .all(|effect| matches!(effect, Effect::ReadPath(_)))
        {
            Self::NotNeeded
        } else if effects
            .iter()
            .all(|effect| matches!(effect, Effect::SaveNote(_) | Effect::SaveUserNote(_)))
        {
            Self::DeleteNote
        } else if effects
            .iter()
            .all(|effect| matches!(effect, Effect::RunProgram { .. }))
            || effects.contains(&Effect::ChangeTests)
        {
            Self::RestoreFiles
        } else {
            Self::Impossible
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// Recusa e encerra a tarefa.
    Stop,
}

/// Silêncio, erro e fim da entrada valem `No`.
pub trait ApprovalPrompt {
    fn ask(&self, request: ApprovalRequest<'_>, is_cancelled: &dyn Fn() -> bool) -> Answer;
}

/// Troca por `\u{...}` tudo que poderia mover o cursor, mudar cores, inverter o
/// texto ou ficar invisível, e assim mostrar uma ação diferente da real.
#[must_use]
pub fn escape_for_terminal(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || is_invisible(c) {
            // Escrever em `String` não falha.
            let _ = write!(escaped, "{}", c.escape_unicode());
        } else {
            escaped.push(c);
        }
    }
    escaped
}

const fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}'
        | '\u{34F}'
        | '\u{61C}'
        | '\u{115F}'..='\u{1160}'
        | '\u{17B4}'..='\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202F}'
        | '\u{205F}'..='\u{206F}'
        | '\u{3000}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF0}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_characters_become_visible() {
        for (hostile, shown) in [
            ("a\u{1b}[2Jb", "a\\u{1b}[2Jb"),
            ("a\rb\nc", "a\\u{d}b\\u{a}c"),
            ("\u{202e}txt.exe", "\\u{202e}txt.exe"),
            ("a\u{200b}b", "a\\u{200b}b"),
            ("\u{9b}31m", "\\u{9b}31m"),
        ] {
            assert_eq!(escape_for_terminal(hostile), shown);
        }
        assert_eq!(escape_for_terminal("ação é 日本 🙂"), "ação é 日本 🙂");
    }
}

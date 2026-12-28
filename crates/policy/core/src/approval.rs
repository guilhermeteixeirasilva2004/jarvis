use std::fmt::Write;

use jarvis_kernel::{Effect, Risk, ToolName};

/// A ação real, nunca a explicação do modelo sobre ela.
#[derive(Debug, Clone, Copy)]
pub struct ApprovalRequest<'a> {
    pub tool: &'a ToolName,
    pub risk: Risk,
    pub arguments: &'a str,
    pub effects: &'a [Effect],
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

/// Uma linha dizendo o que o efeito faz, pronta para o terminal.
#[must_use]
pub fn describe(effect: &Effect) -> String {
    match effect {
        Effect::ReadPath(path) => format!("ler {}", escape_for_terminal(path)),
        Effect::WritePath(path) => format!("escrever em {}", escape_for_terminal(path)),
        Effect::RunProgram { program, args } => {
            let mut text = format!("executar {}", escape_for_terminal(program));
            for arg in args {
                // Aspas deixam claro onde cada argumento começa e termina.
                let _ = write!(text, " \"{}\"", escape_for_terminal(arg));
            }
            text
        }
    }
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

    #[test]
    fn arguments_are_shown_apart() {
        let effect = Effect::RunProgram {
            program: "git".to_owned(),
            args: vec!["push".to_owned(), "a b".to_owned()],
        };
        assert_eq!(describe(&effect), r#"executar git "push" "a b""#);
    }
}

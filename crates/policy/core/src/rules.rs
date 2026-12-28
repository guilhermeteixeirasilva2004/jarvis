use std::fmt::Write;

use jarvis_kernel::{Effect, Risk};

use crate::{escape_for_terminal, paths, programs};

/// Regras fixas mais o pouco que a configuração pode mudar. Nenhuma opção
/// rebaixa o que é R5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// Pasta do projeto, em caminho absoluto e já canônico.
    pub workspace: String,
    /// Pasta pessoal, em caminho absoluto.
    pub home: String,
    pub allowed_programs: Vec<String>,
}

impl Rules {
    /// O maior risco entre os efeitos. Sem efeito declarado, ninguém sabe o que
    /// a ação faz: R5.
    #[must_use]
    pub fn classify(&self, effects: &[Effect]) -> Risk {
        effects
            .iter()
            .map(|effect| match effect {
                Effect::ReadPath(path) => paths::classify(self, path, paths::Access::Read),
                Effect::WritePath(path) => paths::classify(self, path, paths::Access::Write),
                Effect::RunProgram { program, args } => programs::classify(self, program, args),
                // Um texto hostil salvo hoje voltaria em toda conversa (ADR 011).
                Effect::SaveNote(_) => Risk::R3,
                // Mudar o teste é o jeito mais fácil de fingir que o código funciona.
                Effect::ChangeTests => Risk::R3,
                Effect::WithoutCopy => Risk::R4,
            })
            .max()
            .unwrap_or(Risk::R5)
    }

    /// Uma linha dizendo o que o efeito faz, pronta para o terminal.
    pub(crate) fn describe(&self, effect: &Effect) -> String {
        let shown = |path: &str| escape_for_terminal(&paths::absolute(self, path));
        match effect {
            Effect::ReadPath(path) => format!("ler {}", shown(path)),
            Effect::WritePath(path) => format!("escrever em {}", shown(path)),
            Effect::ChangeTests => "MUDAR OU APAGAR TESTES que já existiam nele".to_owned(),
            Effect::WithoutCopy => {
                "sem cópia do projeto antes: ele é grande demais ou a cópia falhou".to_owned()
            }
            Effect::SaveNote(text) => format!(
                "guardar para as próximas conversas deste projeto: \"{}\"",
                escape_for_terminal(text)
            ),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_show_the_real_target() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
        };
        let read = Effect::ReadPath("a/../../x\u{202e}".to_owned());
        assert_eq!(rules.describe(&read), "ler /home/u/x\\u{202e}");
        let write = Effect::WritePath("~/b".to_owned());
        assert_eq!(rules.describe(&write), "escrever em /home/u/b");
        let run = Effect::RunProgram {
            program: "git".to_owned(),
            args: vec!["push".to_owned(), "a b".to_owned()],
        };
        assert_eq!(rules.describe(&run), r#"executar git "push" "a b""#);
        let note = Effect::SaveNote("a\u{202e}".to_owned());
        assert!(rules.describe(&note).ends_with("projeto: \"a\\u{202e}\""));
    }

    #[test]
    fn the_worst_effect_wins_and_no_effect_is_forbidden() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
        };
        let read = Effect::ReadPath("a".to_owned());
        let write = Effect::WritePath("a".to_owned());
        let secret = Effect::ReadPath("/home/u/.ssh/id_rsa".to_owned());
        assert_eq!(rules.classify(std::slice::from_ref(&read)), Risk::R0);
        assert_eq!(rules.classify(&[read.clone(), write.clone()]), Risk::R1);
        assert_eq!(rules.classify(&[secret, read, write]), Risk::R5);
        assert_eq!(
            rules.classify(&[Effect::SaveNote("a".to_owned())]),
            Risk::R3
        );
        let tests = [Effect::WritePath("a".to_owned()), Effect::ChangeTests];
        assert_eq!(rules.classify(&tests), Risk::R3);
        assert!(rules.describe(&Effect::ChangeTests).contains("TESTES"));
        let copyless = rules.classify(&[Effect::ReadPath("a".to_owned()), Effect::WithoutCopy]);
        assert_eq!(copyless, Risk::R4);
        assert_eq!(rules.classify(&[]), Risk::R5);
    }
}

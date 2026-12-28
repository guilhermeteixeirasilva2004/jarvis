use jarvis_kernel::{Effect, Risk};

use crate::{paths, programs};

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
            })
            .max()
            .unwrap_or(Risk::R5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(rules.classify(&[]), Risk::R5);
    }
}

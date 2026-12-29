use std::collections::BTreeMap;
use std::fmt::Write;

use nexus_kernel::{CommitPlan, Effect, Risk, is_main_branch};

use crate::{escape_for_terminal, paths, programs};

/// Quantos commits a pergunta mostra.
const MAX_COMMITS: usize = 30;

/// Regras fixas mais o pouco que a configuração pode mudar. Nenhuma opção
/// rebaixa o que é R5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// Pasta do projeto, em caminho absoluto e já canônico.
    pub workspace: String,
    /// Pasta pessoal, em caminho absoluto.
    pub home: String,
    pub allowed_programs: Vec<String>,
    /// O nível de cada ferramenta externa, como `servidor/ferramenta`. Vem do
    /// usuário, nunca do que o servidor diz de si.
    pub server_tools: BTreeMap<String, Risk>,
}

impl Rules {
    fn server_tool(&self, server: &str, tool: &str) -> Risk {
        self.server_tools
            .get(&format!("{server}/{tool}"))
            .copied()
            .unwrap_or(Risk::R5)
    }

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
                Effect::SaveNote(_) | Effect::SaveUserNote(_) => Risk::R3,
                // A ferramenta já recusa; aqui a regra não depende dela.
                Effect::GitBranch { name: branch, .. } if is_main_branch(branch) => Risk::R5,
                Effect::GitCommit(plan) if is_main_branch(&plan.branch) && !plan.first => Risk::R5,
                Effect::GitPush(plan) if is_main_branch(&plan.branch) => Risk::R5,
                Effect::GitInit | Effect::GitBranch { .. } | Effect::GitCommit(_) => Risk::R3,
                Effect::GitPush(_) => Risk::R4,
                // Mudar o teste é o jeito mais fácil de fingir que o código funciona.
                Effect::ChangeTests => Risk::R3,
                Effect::WithoutCopy => Risk::R4,
                Effect::CallServer { server, tool } => self.server_tool(server, tool),
            })
            .max()
            .unwrap_or(Risk::R5)
    }

    /// Como [`Self::describe`], com uma linha para cada commit de um envio.
    pub(crate) fn describe_all(&self, effects: &[Effect]) -> Vec<String> {
        let mut lines = Vec::new();
        for effect in effects {
            lines.push(self.describe(effect));
            if let Effect::GitPush(plan) = effect {
                let commits = plan.commits.iter().take(MAX_COMMITS);
                lines.extend(
                    commits.map(|commit| format!("commit {}", escape_for_terminal(commit))),
                );
                if plan.commits.len() > MAX_COMMITS {
                    let more = plan.commits.len() - MAX_COMMITS;
                    lines.push(format!("mais {more} commits que não aparecem aqui"));
                }
                if !plan.authors.is_empty() {
                    let authors = escape_for_terminal(&plan.authors.join(", "));
                    lines.push(format!(
                        "quem puder ver o repositório verá os autores: {authors}"
                    ));
                }
            }
        }
        lines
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
            Effect::CallServer { server, tool } => format!(
                "usar a ferramenta externa \"{}\" do servidor \"{}\", com os argumentos da ação",
                escape_for_terminal(tool),
                escape_for_terminal(server)
            ),
            Effect::SaveNote(text) => format!(
                "guardar para as próximas conversas deste projeto: \"{}\"",
                escape_for_terminal(text)
            ),
            Effect::SaveUserNote(text) => format!(
                "guardar sobre você, para as conversas de TODOS os projetos: \"{}\"",
                escape_for_terminal(text)
            ),
            Effect::GitBranch { name, from } => format!(
                "criar o branch \"{}\", a partir de \"{}\", e passar para ele",
                escape_for_terminal(name),
                escape_for_terminal(from)
            ),
            Effect::GitCommit(plan) => describe_commit(plan),
            Effect::GitInit => "começar a usar git neste projeto, no branch \"main\"".to_owned(),
            Effect::GitPush(plan) => format!(
                "ENVIAR PELA INTERNET o branch \"{}\" para {}, com {} commits novos",
                escape_for_terminal(&plan.branch),
                escape_for_terminal(&plan.url),
                plan.commits.len()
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

fn describe_commit(plan: &CommitPlan) -> String {
    let lines: Vec<String> = plan.message.lines().map(escape_for_terminal).collect();
    let mut text = format!(
        "gravar um commit no branch \"{}\", só neste computador, como {}, com a mensagem: \"{}\"",
        escape_for_terminal(&plan.branch),
        escape_for_terminal(&plan.author),
        lines.join(" ⏎ ")
    );
    if !plan.left_out.is_empty() {
        let names: Vec<String> = plan
            .left_out
            .iter()
            .map(|name| escape_for_terminal(name))
            .collect();
        let _ = write!(
            text,
            "; ficam de fora, com cara de segredo: {}",
            names.join(", ")
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_kernel::PushPlan;

    #[test]
    fn descriptions_show_the_real_target() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
            server_tools: BTreeMap::new(),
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
        let user = Effect::SaveUserNote("a\u{202e}".to_owned());
        assert!(
            rules
                .describe(&user)
                .ends_with("TODOS os projetos: \"a\\u{202e}\"")
        );
    }

    #[test]
    fn a_commit_asks_and_the_main_branch_is_forbidden() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
            server_tools: BTreeMap::new(),
        };
        let commit = |branch: &str| {
            Effect::GitCommit(Box::new(CommitPlan {
                branch: branch.to_owned(),
                first: false,
                author: "Ana <a@b>".to_owned(),
                message: "feat: x\n\ny\u{202e}".to_owned(),
                files: vec![],
                left_out: vec![".env".to_owned()],
                tree: String::new(),
            }))
        };
        let branch = |name: &str| Effect::GitBranch {
            name: name.to_owned(),
            from: "main".to_owned(),
        };
        assert_eq!(rules.classify(&[commit("feat/x")]), Risk::R3);
        assert_eq!(rules.classify(&[branch("feat/x")]), Risk::R3);
        for forbidden in [commit("main"), commit("master"), branch("main")] {
            assert_eq!(rules.classify(&[forbidden]), Risk::R5);
        }
        let Effect::GitCommit(mut first) = commit("main") else {
            panic!("not a commit");
        };
        first.first = true;
        assert_eq!(rules.classify(&[Effect::GitCommit(first)]), Risk::R3);
        assert_eq!(
            rules.describe(&commit("feat/x")),
            "gravar um commit no branch \"feat/x\", só neste computador, como Ana <a@b>, com a \
             mensagem: \"feat: x ⏎  ⏎ y\\u{202e}\"; ficam de fora, com cara de segredo: .env"
        );
    }

    #[test]
    fn a_push_shows_everything_that_leaves_and_never_goes_to_main() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
            server_tools: BTreeMap::new(),
        };
        let push = |branch: &str, commits: usize| {
            Effect::GitPush(Box::new(PushPlan {
                url: "https://github.com/a/b".to_owned(),
                branch: branch.to_owned(),
                head: String::new(),
                commits: vec!["abc x\u{202e}".to_owned(); commits],
                authors: vec!["Ana <a@b>".to_owned()],
            }))
        };
        assert_eq!(rules.classify(&[push("feat/x", 1)]), Risk::R4);
        assert_eq!(rules.classify(&[push("main", 1)]), Risk::R5);
        assert_eq!(rules.classify(&[Effect::GitInit]), Risk::R3);
        let shown = rules.describe_all(&[push("feat/x", 32)]);
        assert_eq!(shown.len(), 1 + MAX_COMMITS + 2);
        assert!(shown[0].contains("https://github.com/a/b, com 32 commits"));
        assert_eq!(shown[1], "commit abc x\\u{202e}");
        assert_eq!(shown[31], "mais 2 commits que não aparecem aqui");
        assert!(shown[32].ends_with("Ana <a@b>"));
    }

    #[test]
    fn an_external_tool_has_only_the_level_the_user_gave() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
            server_tools: [("notas/ler".to_owned(), Risk::R0)].into(),
        };
        let call = |server: &str, tool: &str| Effect::CallServer {
            server: server.to_owned(),
            tool: tool.to_owned(),
        };
        assert_eq!(rules.classify(&[call("notas", "ler")]), Risk::R0);
        for unknown in [call("notas", "apagar"), call("outro", "ler")] {
            assert_eq!(rules.classify(&[unknown]), Risk::R5);
        }
        let shown = rules.describe(&call("notas", "ler\u{202e}"));
        assert!(shown.contains("\"ler\\u{202e}\" do servidor \"notas\""));
    }

    #[test]
    fn the_worst_effect_wins_and_no_effect_is_forbidden() {
        let rules = Rules {
            workspace: "/home/u/p".to_owned(),
            home: "/home/u".to_owned(),
            allowed_programs: vec![],
            server_tools: BTreeMap::new(),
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
        assert_eq!(
            rules.classify(&[Effect::SaveUserNote("a".to_owned())]),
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

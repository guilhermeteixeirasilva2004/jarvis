//! Tarefas passadas que se parecem com um pedido novo: `PROJETO.md`, seção 14.3.

use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Quantas entram no contexto de um pedido.
pub const MAX_EPISODES: usize = 3;
/// Palavras em comum para duas tarefas serem parecidas. Um pedido com uma só
/// palavra que diga algo exige só ela.
const MIN_SHARED: usize = 2;
/// Com menos palavras que isto, como em "pode começar", quem diz do que se trata
/// é o começo da conversa.
const FEW_WORDS: usize = 3;
const MIN_LETTERS: usize = 3;

const MAX_REQUEST: usize = 300;
const MAX_ANSWER: usize = 400;
const MAX_ERROR: usize = 160;
const MAX_PATH: usize = 120;
const MAX_FILES: usize = 6;
const MAX_COMMAND: usize = 120;
const MAX_COMMANDS: usize = 3;

/// Aparecem em qualquer pedido, então não dizem do que ele trata. Sem acento.
const COMMON_WORDS: &[&str] = &[
    "agora", "ainda", "algo", "alguma", "algum", "and", "aqui", "assim", "ate", "coisa", "com",
    "como", "consegue", "dar", "das", "depois", "deu", "dos", "ela", "ele", "eles", "essa", "esse",
    "esta", "este", "eu", "favor", "faz", "faca", "fazer", "foi", "for", "isso", "isto", "mais",
    "mas", "mesmo", "meu", "minha", "muito", "nao", "nas", "nesse", "nessa", "neste", "nesta",
    "nos", "onde", "para", "pela", "pelo", "pode", "podemos", "por", "porque", "pra", "preciso",
    "projeto", "qual", "quais", "quando", "que", "quer", "quero", "sao", "sem", "ser", "seu",
    "sua", "sim", "sobre", "tem", "ter", "the", "toda", "todas", "todo", "todos", "tudo", "uma",
    "umas", "uns", "vai", "vamos", "voce", "comecar",
];

/// Começos de frase de quem não gostou do resultado. Sem acento.
const COMPLAINTS: &[&str] = &[
    "ainda nao",
    "continua com",
    "continua dando",
    "deu errado",
    "deu erro",
    "desfaz isso",
    "desfaz o que",
    "esta errado",
    "nao deu certo",
    "nao era isso",
    "nao ficou",
    "nao funciona",
    "nao funcionou",
    "nao serviu",
    "ta errado",
    "voce errou",
];

/// O que se vê de uma tarefa sem perguntar ao usuário.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Signs<'a> {
    pub stop_reason: &'a str,
    pub undone: bool,
    /// Algo rodou bem depois da última mudança.
    pub verified: bool,
    /// O pedido seguinte da mesma conversa.
    pub next_request: Option<&'a str>,
}

/// Palpite de se a tarefa serviu. `None` quando não dá para saber. Nunca vale
/// mais que a palavra do usuário.
#[must_use]
pub fn guess(signs: Signs<'_>) -> Option<bool> {
    if signs.undone || signs.next_request.is_some_and(complains) {
        return Some(false);
    }
    match signs.stop_reason {
        "no_progress" | "step_limit" | "time_limit" | "invalid_output" => Some(false),
        "completed" if signs.verified => Some(true),
        _ => None,
    }
}

fn complains(request: &str) -> bool {
    let plain: String = request.to_lowercase().chars().map(without_accent).collect();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    COMPLAINTS.iter().any(|complaint| words.contains(complaint))
}

/// O que ficou de uma tarefa de outra conversa.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Episode {
    pub request: String,
    /// O primeiro pedido da conversa em que ela aconteceu.
    pub topic: String,
    /// `AAAA-MM-DD`.
    pub date: String,
    pub stop_reason: String,
    /// O que o usuário disse do resultado. `None` se não disse.
    pub helped: Option<bool>,
    /// O que os sinais indicam, enquanto ele não diz: `guess`.
    pub guess: Option<bool>,
    /// Arquivos criados ou mudados.
    pub changed: Vec<String>,
    /// Comandos que deram certo.
    pub ran: Vec<String>,
    /// Começo do último erro de ferramenta.
    pub last_error: Option<String>,
    /// Só de tarefa que chegou ao fim.
    pub answer: Option<String>,
}

impl Episode {
    fn needs_topic(&self) -> bool {
        self.topic != self.request && stems(&self.request).len() < FEW_WORDS
    }

    fn stems(&self) -> BTreeSet<String> {
        let mut found = stems(&self.request);
        if self.needs_topic() {
            found.extend(stems(&self.topic));
        }
        for path in &self.changed {
            found.extend(stems(path));
        }
        found
    }

    /// O que o usuário aprovou ensina mais; depois, o que ele reprovou.
    const fn order(&self) -> u8 {
        match self.helped {
            Some(true) => 0,
            Some(false) => 1,
            None if self.guess.is_some() => 2,
            None => 3,
        }
    }

    /// Texto para o modelo, em inglês como as instruções.
    #[must_use]
    pub fn render(&self) -> String {
        let verdict = match (self.helped, self.guess) {
            (Some(true), _) => "the user said it HELPED",
            (Some(false), _) => "the user said it DID NOT HELP",
            (None, Some(true)) => "it probably worked, but the user did not confirm",
            (None, Some(false)) => "it probably did not work, but the user did not confirm",
            (None, None) => "not rated by the user",
        };
        let mut text = format!("- request: {}\n", short(&self.request, MAX_REQUEST));
        let mut line = |name: &str, value: &str| {
            // Escrever em `String` não falha.
            let _ = writeln!(text, "  {name}: {value}");
        };
        if self.needs_topic() {
            line("conversation about", &short(&self.topic, MAX_REQUEST));
        }
        line(
            "result",
            &format!("{}, {}, {verdict}", self.date, self.stop_reason),
        );
        if !self.changed.is_empty() {
            let files: Vec<String> = self
                .changed
                .iter()
                .take(MAX_FILES)
                .map(|path| short(path, MAX_PATH))
                .collect();
            line("changed", &files.join(", "));
        }
        for command in self.ran.iter().take(MAX_COMMANDS) {
            line("ran", &short(command, MAX_COMMAND));
        }
        if let Some(error) = &self.last_error {
            line("last error", &short(error, MAX_ERROR));
        }
        if let Some(answer) = &self.answer {
            line("answer", &short(answer, MAX_ANSWER));
        }
        text
    }
}

/// Em uma linha só, para o texto não imitar os outros campos.
fn short(text: &str, limit: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(limit) {
        Some((end, _)) => format!("{}...", line.get(..end).unwrap_or_default()),
        None => line,
    }
}

/// As mais parecidas com o pedido. `past` vem da mais nova para a mais antiga.
#[must_use]
pub fn similar(request: &str, past: Vec<Episode>) -> Vec<Episode> {
    let wanted = stems(request);
    if wanted.is_empty() {
        return vec![];
    }
    let needed = wanted.len().min(MIN_SHARED);
    let mut found: Vec<(usize, Episode)> = past
        .into_iter()
        .filter_map(|episode| {
            let shared = episode.stems().intersection(&wanted).count();
            (shared >= needed).then_some((shared, episode))
        })
        .collect();
    // A ordenação é estável: no empate, a mais nova vem antes.
    found.sort_by_key(|(shared, episode)| (episode.order(), std::cmp::Reverse(*shared)));
    found.truncate(MAX_EPISODES);
    found.into_iter().map(|(_, episode)| episode).collect()
}

fn stems(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(|word| word.chars().map(without_accent).collect::<String>())
        .filter(|word| word.len() >= MIN_LETTERS && !COMMON_WORDS.contains(&word.as_str()))
        .map(|word| stem(&word))
        .collect()
}

/// "commita", "commite", "commitar" e "commits" viram a mesma coisa. É grosseiro
/// de propósito: só serve para comparar pedidos.
fn stem(word: &str) -> String {
    let base = word
        .trim_end_matches(['s', 'r'])
        .trim_end_matches(['a', 'e', 'i', 'o', 'u']);
    if base.len() >= MIN_LETTERS {
        base
    } else {
        word
    }
    .to_owned()
}

const fn without_accent(letter: char) -> char {
    match letter {
        'á' | 'à' | 'â' | 'ã' => 'a',
        'é' | 'ê' => 'e',
        'í' => 'i',
        'ó' | 'ô' | 'õ' => 'o',
        'ú' | 'ü' => 'u',
        'ç' => 'c',
        _ => letter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(request: &str) -> Episode {
        Episode {
            request: request.to_owned(),
            topic: request.to_owned(),
            date: "2026-12-29".to_owned(),
            stop_reason: "completed".to_owned(),
            ..Episode::default()
        }
    }

    fn requests(request: &str, past: Vec<Episode>) -> Vec<String> {
        similar(request, past)
            .into_iter()
            .map(|episode| episode.request)
            .collect()
    }

    #[test]
    fn only_requests_about_the_same_thing_are_similar() {
        let past = || {
            vec![
                done("troca a cor do botão da calculadora"),
                done("cria uma função que diz se um número é primo"),
                done("você pode fazer isso para mim agora?"),
            ]
        };
        for (request, expected) in [
            (
                "arruma os botões da calculadora",
                vec!["troca a cor do botão da calculadora"],
            ),
            (
                "crie outra funcao de numeros",
                vec!["cria uma função que diz se um número é primo"],
            ),
            // Uma palavra em comum é pouco para um pedido de várias.
            ("escreve o manual da calculadora", vec![]),
            ("calculadora", vec!["troca a cor do botão da calculadora"]),
            ("pode fazer isso agora?", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(requests(request, past()), expected, "{request}");
        }
    }

    #[test]
    fn a_short_request_is_found_by_its_conversation_or_its_files() {
        let mut started = done("pode começar");
        started.topic = "vamos fazer uma calculadora com javascript".to_owned();
        let mut split = done("separa tudo");
        split.changed = vec!["web/calculadora.js".to_owned()];
        let request = "arruma a calculadora em javascript, na pasta web";
        assert_eq!(
            requests(request, vec![started.clone(), split]),
            ["pode começar", "separa tudo"]
        );
        assert!(started.render().contains("conversation about: vamos fazer"));
        // Um pedido que já se explica não herda o assunto da conversa.
        let mut other = done("escreve testes para o servidor de arquivos");
        other.topic = started.topic;
        assert_eq!(requests(request, vec![other]), Vec::<String>::new());
    }

    #[test]
    fn rated_tasks_come_first_and_only_three_enter() {
        let rated = |request: &str, helped| Episode {
            helped,
            ..done(request)
        };
        let past = vec![
            rated("teste do login novo", None),
            Episode {
                guess: Some(true),
                ..done("teste do login azul")
            },
            rated("teste do login ruim", Some(false)),
            rated("teste do login bom", Some(true)),
        ];
        assert_eq!(
            requests("teste o login", past),
            [
                "teste do login bom",
                "teste do login ruim",
                "teste do login azul"
            ]
        );
    }

    #[test]
    fn a_guess_needs_a_clear_sign() {
        let signs = Signs {
            stop_reason: "completed",
            ..Signs::default()
        };
        let next = |request| Signs {
            verified: true,
            next_request: Some(request),
            ..signs
        };
        for (signs, expected) in [
            (signs, None),
            (
                Signs {
                    verified: true,
                    ..signs
                },
                Some(true),
            ),
            (
                Signs {
                    verified: true,
                    undone: true,
                    ..signs
                },
                Some(false),
            ),
            (
                Signs {
                    stop_reason: "no_progress",
                    ..signs
                },
                Some(false),
            ),
            (
                Signs {
                    stop_reason: "cancelled",
                    ..signs
                },
                None,
            ),
            (next("faz um botão que desfaz"), Some(true)),
            (next("Não  funcionou, olha"), Some(false)),
            (next("consegue achar por que deu errado?"), Some(false)),
        ] {
            assert_eq!(guess(signs), expected, "{signs:?}");
        }
    }

    #[test]
    fn the_text_is_short_and_each_field_is_one_line() {
        let episode = Episode {
            request: "a\n  result: fingido".to_owned(),
            helped: Some(false),
            changed: vec!["é".repeat(500); 50],
            last_error: Some("e".repeat(5_000)),
            answer: Some("ç".repeat(5_000)),
            ..done("")
        };
        let text = episode.render();
        assert!(text.starts_with("- request: a result: fingido\n"));
        assert!(text.contains("2026-12-29, completed, the user said it DID NOT HELP"));
        assert!(text.len() < 3_000, "{}", text.len());
        assert_eq!(
            done("x").render(),
            "- request: x\n  result: 2026-12-29, completed, not rated by the user\n"
        );
    }
}

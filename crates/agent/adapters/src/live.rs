//! Mostra a resposta enquanto ela é escrita. Só para os olhos de quem usa: o
//! que decide continua sendo a resposta completa, já validada.

/// O que aconteceu na resposta em andamento. Os textos vêm do modelo: são dados
/// não confiáveis.
#[derive(Debug, Clone, PartialEq)]
pub enum Live {
    /// Uma tentativa começou. O que apareceu da anterior não vale mais.
    Started,
    /// Pedaço da resposta final.
    Answer(String),
    /// Pedaço de uma chamada de ferramenta: o nome e depois os argumentos.
    Tool(String),
    /// Velocidade em tokens por segundo, quando o servidor informa.
    Finished {
        reading: Option<f64>,
        writing: Option<f64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Answer,
    Tool,
}

/// Lê aos poucos `{"answer": texto}` ou `{"tool": nome, "arguments": {...}}`.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    kind: Option<Kind>,
    depth: usize,
    /// Textos já terminados no primeiro nível: chaves e valores.
    strings: usize,
    first_key: String,
    in_string: bool,
    escape: Option<String>,
    high_surrogate: Option<u32>,
}

impl Reader {
    pub(crate) fn push(&mut self, delta: &str) -> Option<Live> {
        let mut shown = String::new();
        for c in delta.chars() {
            self.read(c, &mut shown);
        }
        let kind = self.kind.filter(|_| !shown.is_empty())?;
        Some(match kind {
            Kind::Answer => Live::Answer(shown),
            Kind::Tool => Live::Tool(shown),
        })
    }

    fn read(&mut self, c: char, shown: &mut String) {
        if self.in_string {
            self.read_text(c, shown);
            return;
        }
        match c {
            '"' => self.in_string = true,
            '{' | '[' => self.depth += 1,
            _ => {}
        }
        // Só os argumentos da ferramenta têm um segundo nível.
        if self.depth >= 2 {
            shown.push(c);
        }
        if matches!(c, '}' | ']') {
            self.depth = self.depth.saturating_sub(1);
        }
    }

    fn read_text(&mut self, c: char, shown: &mut String) {
        if let Some(mut escape) = self.escape.take() {
            escape.push(c);
            match decode(&escape) {
                Decoded::Incomplete => self.escape = Some(escape),
                Decoded::Char(c) => self.text(c, shown),
                Decoded::Unit(unit) => self.unit(unit, shown),
            }
            return;
        }
        match c {
            '\\' => self.escape = Some(String::new()),
            '"' => self.end_text(shown),
            _ => self.text(c, shown),
        }
    }

    /// Uma metade de um caractere que o JSON escreve em duas partes, ou um
    /// caractere inteiro.
    fn unit(&mut self, unit: u32, shown: &mut String) {
        let c = match (self.high_surrogate.take(), unit) {
            (_, 0xD800..=0xDBFF) => {
                self.high_surrogate = Some(unit);
                return;
            }
            (Some(high), 0xDC00..=0xDFFF) => {
                char::from_u32(0x1_0000 + ((high - 0xD800) << 10) + (unit - 0xDC00))
            }
            _ => char::from_u32(unit),
        };
        self.text(c.unwrap_or(char::REPLACEMENT_CHARACTER), shown);
    }

    fn text(&mut self, c: char, shown: &mut String) {
        if self.depth >= 2 {
            shown.push(c);
        } else if self.strings == 0 {
            self.first_key.push(c);
        } else if self.strings == 1 && self.kind.is_some() {
            shown.push(c);
        }
    }

    fn end_text(&mut self, shown: &mut String) {
        self.in_string = false;
        if self.depth >= 2 {
            shown.push('"');
            return;
        }
        self.strings += 1;
        match self.strings {
            1 => {
                self.kind = match self.first_key.as_str() {
                    "answer" => Some(Kind::Answer),
                    "tool" => Some(Kind::Tool),
                    _ => None,
                }
            }
            2 if self.kind == Some(Kind::Tool) => shown.push(' '),
            _ => {}
        }
    }
}

enum Decoded {
    Incomplete,
    Char(char),
    Unit(u32),
}

/// `escape` é o que veio depois da barra.
fn decode(escape: &str) -> Decoded {
    if let Some(digits) = escape.strip_prefix('u') {
        return if digits.chars().count() < 4 {
            Decoded::Incomplete
        } else {
            Decoded::Unit(u32::from_str_radix(digits, 16).unwrap_or(0xFFFD))
        };
    }
    Decoded::Char(match escape {
        "n" => '\n',
        "t" => '\t',
        "r" => '\r',
        "b" => '\u{8}',
        "f" => '\u{c}',
        other => other.chars().next().unwrap_or(char::REPLACEMENT_CHARACTER),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O mesmo texto tem de aparecer, não importa onde os pedaços foram cortados.
    fn shown(json: &str) -> (String, String) {
        let mut results = (1..=json.chars().count()).map(|size| {
            let (mut answer, mut tool) = (String::new(), String::new());
            let mut reader = Reader::default();
            let chars: Vec<char> = json.chars().collect();
            for part in chars.chunks(size) {
                match reader.push(&part.iter().collect::<String>()) {
                    Some(Live::Answer(text)) => answer.push_str(&text),
                    Some(Live::Tool(text)) => tool.push_str(&text),
                    _ => {}
                }
            }
            (answer, tool)
        });
        let first = results.next().unwrap();
        assert!(results.all(|other| other == first), "{json}");
        first
    }

    #[test]
    fn an_answer_appears_decoded() {
        let json = r#" { "answer" : "olá \"você\"\nação \\ \u00e9 \ud83d\ude42 {x}" } "#;
        assert_eq!(
            shown(json),
            ("olá \"você\"\nação \\ é 🙂 {x}".to_owned(), String::new())
        );
        assert_eq!(shown(r#"{"answer":"\ud83dx"}"#).0, "x");
    }

    #[test]
    fn a_tool_call_shows_the_name_and_the_arguments() {
        let json = r#"{"tool":"write_file","arguments":{"path":"a","content":"x {\n}","n":[1]}}"#;
        assert_eq!(
            shown(json).1,
            "write_file {\"path\":\"a\",\"content\":\"x {\n}\",\"n\":[1]}"
        );
    }

    #[test]
    fn anything_else_shows_nothing() {
        for other in [
            "",
            "oi",
            r#"{"x":"y"}"#,
            r#"["a","b"]"#,
            "}}}]",
            r#"{"answ"#,
        ] {
            assert_eq!(shown(&format!("{other} ")), Default::default(), "{other}");
        }
    }
}

//! O modelo às vezes troca só a primeira linha de uma função pela função
//! inteira, e o arquivo fica com o corpo repetido. Ou esquece
//! de fechar um parêntese. A conta do que abre e fecha denuncia os dois.

use std::ops::Range;
use std::path::Path;

use crate::find;

const MAX_BLOCK_BYTES: usize = 2_000;

/// Por que a edição deixaria o arquivo com algo aberto, ou fechado a mais. `None`
/// se não deixa, ou se não dá para saber.
pub(crate) fn problem(path: &str, before: &str, after: &str, old: &str) -> Option<String> {
    let extension = Path::new(path).extension()?.to_str()?;
    if !matches!(
        extension,
        "rs" | "go" | "js" | "jsx" | "ts" | "tsx" | "c" | "h" | "cpp" | "java"
    ) {
        return None;
    }
    if !is_balanced(&brackets(before)?) || is_balanced(&brackets(after)?) {
        return None;
    }
    let advice = block(before, old).map_or_else(
        || "Call read_file, then call edit_file again".to_owned(),
        |block| {
            format!(
                "Call edit_file again now, with old being exactly these lines:\n{block}\n\
                 and new being the complete code that replaces all of them"
            )
        },
    );
    Some(format!(
        "nothing was changed, because a bracket would be missing or left over. \
         {advice}, closing every ( [ {{ that it opens"
    ))
}

/// As linhas de onde `old` começa até fechar o que foi aberto nelas.
fn block<'a>(text: &'a str, old: &str) -> Option<&'a str> {
    let place = match text.find(old) {
        Some(start) => start..start + old.len(),
        None => find::ignoring_spaces(text, old)?,
    };
    let start = text
        .get(..place.start)?
        .rfind('\n')
        .map_or(0, |line| line + 1);
    let mut open = Vec::new();
    let mut end = None;
    let line_end = |at: usize| {
        let rest = text.get(at..).unwrap_or_default();
        at + rest.find('\n').unwrap_or(rest.len())
    };
    for (at, bracket) in brackets(text)?.into_iter().filter(|(at, _)| *at >= start) {
        // Nada aberto ao fim de `old`: são só as linhas dele.
        if at >= place.end && open.is_empty() {
            break;
        }
        follow(&mut open, bracket)?;
        if at >= place.end && open.is_empty() {
            end = Some(line_end(at));
            break;
        }
    }
    if !open.is_empty() {
        return None;
    }
    let end = end.unwrap_or_else(|| line_end(place.end));
    let block = text.get(start..end)?;
    (block.len() <= MAX_BLOCK_BYTES).then_some(block)
}

fn is_balanced(brackets: &[(usize, char)]) -> bool {
    let mut open = Vec::new();
    brackets
        .iter()
        .all(|(_, bracket)| follow(&mut open, *bracket).is_some())
        && open.is_empty()
}

/// Abre ou fecha. `None` se fecha o que não está aberto.
fn follow(open: &mut Vec<char>, bracket: char) -> Option<()> {
    let opening = match bracket {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => {
            open.push(bracket);
            return Some(());
        }
    };
    (open.pop()? == opening).then_some(())
}

/// Os sinais que são código, e não texto ou comentário. `None` se um texto não
/// termina: aí o resto da conta não vale.
fn brackets(text: &str) -> Option<Vec<(usize, char)>> {
    scan(text).map(|(found, _)| found)
}

/// Uma quebra de linha de verdade dentro de aspas vira `\n`. O modelo confunde
/// as duas ao copiar código.
pub(crate) fn escape_breaks(text: &str) -> String {
    // Três aspas são texto de várias linhas.
    if text.contains("\"\"\"") {
        return text.to_owned();
    }
    let mut escaped = text.to_owned();
    let (_, quoted) = scan(text).unwrap_or_default();
    // De trás para a frente, para as posições continuarem valendo.
    for place in quoted.into_iter().rev() {
        if let Some(part) = text.get(place.clone()) {
            escaped.replace_range(place, &part.replace('\n', "\\n"));
        }
    }
    escaped
}

/// Os sinais e os textos entre aspas.
type Found = (Vec<(usize, char)>, Vec<Range<usize>>);

fn scan(text: &str) -> Option<Found> {
    let mut found = Vec::new();
    let mut strings = Vec::new();
    let mut at = 0;
    let mut in_word = false;
    while let Some(c) = text.get(at..)?.chars().next() {
        let rest = text.get(at..)?;
        let was_in_word = std::mem::replace(&mut in_word, c.is_alphanumeric() || c == '_');
        at += match c {
            '(' | ')' | '[' | ']' | '{' | '}' => {
                found.push((at, c));
                1
            }
            '"' => {
                let length = quoted(rest, '"')?;
                strings.push(at..at + length);
                length
            }
            '`' => rest.get(1..)?.find('`')? + 2,
            '\'' => character(rest),
            'r' if !was_in_word => raw(rest)?,
            '/' if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => rest.find("*/")? + 2,
            _ => c.len_utf8(),
        };
    }
    Some((found, strings))
}

/// Tamanho de um texto entre aspas, contando com elas.
fn quoted(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if c == quote => return Some(at + c.len_utf8()),
            _ => {}
        }
    }
    None
}

/// `'{'` é um caractere; `'a` é um tempo de vida do Rust.
fn character(text: &str) -> usize {
    let mut next = text.chars().skip(1);
    match (next.next(), next.next()) {
        (Some('\\'), _) => quoted(text, '\'').unwrap_or(1),
        (Some(c), Some('\'')) => c.len_utf8() + 2,
        _ => 1,
    }
}

/// `r"..."` e `r#"..."#`. Outra coisa que comece com `r` anda uma letra.
fn raw(text: &str) -> Option<usize> {
    let hashes = text.chars().skip(1).take_while(|c| *c == '#').count();
    let open = hashes + 2;
    if text.as_bytes().get(open - 1) != Some(&b'"') {
        return Some(1);
    }
    let close = format!("\"{}", "#".repeat(hashes));
    Some(open + text.get(open..)?.find(&close)? + close.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "fn a() {\n    if x {\n        y();\n    }\n}\n\nfn b() {}\n";

    fn edit(old: &str, new: &str) -> Option<String> {
        problem("a.rs", CODE, &CODE.replacen(old, new, 1), old)
    }

    #[test]
    fn replacing_only_the_first_line_of_a_function_is_refused() {
        let message = edit("fn a() {", "fn a() {\n    z();\n}").unwrap();
        assert!(message.contains("lines:\nfn a() {\n    if x {\n        y();\n    }\n}\nand new"));
        // Começa fechando o que veio antes, então não há um bloco para mostrar.
        let message = edit("    }\n}", "    }").unwrap();
        assert!(message.contains("Call read_file"), "{message}");
        assert!(edit("fn a() {\n    if x {", "fn a() {").is_some());
    }

    #[test]
    fn good_edits_pass() {
        assert_eq!(edit("y();", "if z { w(); }"), None);
        assert_eq!(edit("fn a() {", "fn c() {"), None);
        assert_eq!(edit("y();", "y(\"{\", '{', '\\'', r#\"\"{\"#); // {"), None);
        // Um arquivo que já estava quebrado, ou em que chave não é código.
        assert_eq!(problem("a.rs", "fn a() {", "fn a() {{", "{"), None);
        assert_eq!(problem("a.md", "{}", "{", "}"), None);
        assert_eq!(problem("a.rs", "{}", "{ \"", "}"), None);
    }

    #[test]
    fn a_parenthesis_left_open_is_refused() {
        let message = edit("y();", "y(make(1);").unwrap();
        assert!(
            message.contains("lines:\n        y();\nand new"),
            "{message}"
        );
        assert!(edit("y();", "y(];").is_some());
        assert_eq!(edit("y();", "y([1]);"), None);
    }

    #[test]
    fn line_breaks_are_escaped_only_inside_quotes() {
        assert_eq!(
            escape_breaks("a(\"é\n\", 'b')\n// \"\nc(\"\n\n\")\n"),
            "a(\"é\\n\", 'b')\n// \"\nc(\"\\n\\n\")\n"
        );
        for same in ["\"\"\"a\nb\"\"\"", "a(\"b\nc", "`a\nb`", "a\nb"] {
            assert_eq!(escape_breaks(same), same);
        }
    }

    #[test]
    fn only_brackets_that_are_code_count() {
        let count = |text: &str| brackets(text).map(|found| found.len());
        assert_eq!(
            count("fn<'a>x: &'a str { '{'; '\\u{1}'; \"\\\"{\"; }"),
            Some(2)
        );
        assert_eq!(count("r\"\\\"; { /* { */ // {\n } `{`"), Some(2));
        assert_eq!(count("for r in é { var\"{\" }"), Some(2));
        assert_eq!(count("\"{"), None);
    }
}

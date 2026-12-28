//! O modelo às vezes troca só a primeira linha de uma função pela função
//! inteira, e o arquivo fica com o corpo repetido. As chaves denunciam isso.

use std::path::Path;

use crate::find;

const MAX_BLOCK_BYTES: usize = 2_000;

/// Por que a edição deixaria o arquivo com chaves sobrando ou faltando. `None`
/// se não deixa, ou se não dá para saber.
pub(crate) fn problem(path: &str, before: &str, after: &str, old: &str) -> Option<String> {
    let extension = Path::new(path).extension()?.to_str()?;
    if !matches!(
        extension,
        "rs" | "go" | "js" | "jsx" | "ts" | "tsx" | "c" | "h" | "cpp" | "java"
    ) {
        return None;
    }
    if !is_balanced(&braces(before)?) || is_balanced(&braces(after)?) {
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
        "nothing was changed, because the file would end with a missing or an extra brace. \
         {advice}, with one }} for each {{"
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
    let mut depth = 0_u32;
    let mut end = None;
    for (at, brace) in braces(text)?.into_iter().filter(|(at, _)| *at >= start) {
        if brace == '{' {
            depth += 1;
        } else {
            depth = depth.checked_sub(1)?;
        }
        if depth == 0 && at + 1 >= place.end {
            end = Some(at + 1);
            break;
        }
    }
    let block = text.get(start..end?)?;
    (block.len() <= MAX_BLOCK_BYTES).then_some(block)
}

fn is_balanced(braces: &[(usize, char)]) -> bool {
    let mut depth = 0_u32;
    for (_, brace) in braces {
        match (brace, depth) {
            ('{', _) => depth += 1,
            (_, 0) => return false,
            _ => depth -= 1,
        }
    }
    depth == 0
}

/// As chaves que são código, e não texto ou comentário. `None` se um texto não
/// termina: aí o resto da conta não vale.
fn braces(text: &str) -> Option<Vec<(usize, char)>> {
    let mut found = Vec::new();
    let mut at = 0;
    let mut in_word = false;
    while let Some(c) = text.get(at..)?.chars().next() {
        let rest = text.get(at..)?;
        let was_in_word = std::mem::replace(&mut in_word, c.is_alphanumeric() || c == '_');
        at += match c {
            '{' | '}' => {
                found.push((at, c));
                1
            }
            '"' => quoted(rest, '"')?,
            '`' => rest.get(1..)?.find('`')? + 2,
            '\'' => character(rest),
            'r' if !was_in_word => raw(rest)?,
            '/' if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => rest.find("*/")? + 2,
            _ => c.len_utf8(),
        };
    }
    Some(found)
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
        let message = edit("        y();", "        y();\n    }").unwrap();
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
    fn only_braces_that_are_code_count() {
        let count = |text: &str| braces(text).map(|found| found.len());
        assert_eq!(
            count("fn f<'a>(x: &'a str) { '{'; '\\u{1}'; \"\\\"{\"; }"),
            Some(2)
        );
        assert_eq!(count("r\"\\\"; { /* { */ // {\n } `{`"), Some(2));
        assert_eq!(count("for r in é { var\"{\" }"), Some(2));
        assert_eq!(count("\"{"), None);
    }
}

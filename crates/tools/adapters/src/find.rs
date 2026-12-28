//! Acha no arquivo o trecho que o modelo quis dizer, mesmo copiado com erro.

use std::ops::Range;

const MAX_SUGGESTION_BYTES: usize = 800;
/// Fração mínima de palavras em comum para sugerir um trecho.
const MIN_COMMON: usize = 2;

/// Onde `old` aparece em `text` sem contar espaços e quebras de linha. `None`
/// se não aparecer, ou se houver mais de um lugar.
pub(crate) fn ignoring_spaces(text: &str, old: &str) -> Option<Range<usize>> {
    let wanted: String = old.chars().filter(|c| !c.is_whitespace()).collect();
    if wanted.is_empty() {
        return None;
    }
    let mut packed = String::with_capacity(text.len());
    // Posição original de cada byte do texto sem espaços.
    let mut positions = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices().filter(|(_, c)| !c.is_whitespace()) {
        packed.push(c);
        positions.extend(std::iter::repeat_n((at, at + c.len_utf8()), c.len_utf8()));
    }
    let first = packed.find(&wanted)?;
    let next = first + packed.get(first..)?.chars().next()?.len_utf8();
    if packed.get(next..)?.contains(&wanted) {
        return None;
    }
    let (start, _) = positions.get(first)?;
    let (_, end) = positions.get(first + wanted.len() - 1)?;
    Some(*start..*end)
}

/// O trecho do arquivo mais parecido com `old`, para o modelo copiar certo.
pub(crate) fn closest<'a>(text: &'a str, old: &str) -> Option<&'a str> {
    let words = |line: &str| -> Vec<String> {
        line.split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    // A linha com mais palavras é a que melhor identifica o lugar.
    let (offset, wanted) = old
        .lines()
        .map(words)
        .enumerate()
        .max_by_key(|(at, words)| (words.len(), std::cmp::Reverse(*at)))?;
    let common = |line: &str| {
        let found = words(line);
        wanted.iter().filter(|word| found.contains(word)).count()
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (best, score) = lines
        .iter()
        .enumerate()
        .map(|(at, line)| (at, common(line)))
        .max_by_key(|(at, score)| (*score, std::cmp::Reverse(*at)))?;
    if score == 0 || score * MIN_COMMON < wanted.len() {
        return None;
    }
    let first = best.saturating_sub(offset);
    let start: usize = lines.iter().take(first).map(|line| line.len()).sum();
    let length: usize = lines
        .iter()
        .skip(first)
        .take(old.lines().count().max(1))
        .map(|line| line.len())
        .sum();
    let found = text.get(start..start + length)?;
    let end = found.floor_char_boundary(MAX_SUGGESTION_BYTES);
    found.get(..end).map(|found| found.trim_end_matches('\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str =
        "fn main() {\n    println!(\"é {}\", 1);\n}\n\nfn soma(a: i32) -> i32 {\n    a\n}\n";

    fn found<'a>(text: &'a str, old: &str) -> Option<&'a str> {
        ignoring_spaces(text, old).map(|range| &text[range])
    }

    #[test]
    fn spaces_and_line_breaks_do_not_matter() {
        let main = "fn main() {\n    println!(\"é {}\", 1);\n}";
        assert_eq!(
            found(CODE, "fn main() { println!(\"é {}\", 1); }"),
            Some(main)
        );
        assert_eq!(
            found(CODE, "\n fn main(){println!(\"é {}\",1);}\n"),
            Some(main)
        );
        assert_eq!(found("a é", "é"), Some("é"));
    }

    #[test]
    fn a_doubtful_place_is_not_a_place() {
        assert_eq!(found("a b\na  b\n", "a b"), None);
        assert_eq!(found("aaa", "a a"), None);
        assert_eq!(found(CODE, "fn outra()"), None);
        assert_eq!(found(CODE, " \n"), None);
    }

    #[test]
    fn the_most_similar_lines_are_suggested() {
        assert_eq!(
            closest(CODE, "fn soma(a: u32) -> u32 {\n    a\n}"),
            Some("fn soma(a: i32) -> i32 {\n    a\n}")
        );
        assert_eq!(closest(CODE, "struct Cliente;"), None);
        assert_eq!(closest(CODE, ""), None);
        assert_eq!(closest("", "a"), None);
        let long = "palavra ".repeat(500);
        assert!(closest(&long, "palavra").unwrap().len() <= MAX_SUGGESTION_BYTES);
    }
}

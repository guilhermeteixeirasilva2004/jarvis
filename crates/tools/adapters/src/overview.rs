use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use nexus_tools_core::RunLimits;

use crate::FileTools;
use crate::walk::Kind;

const MAX_FILES: usize = 60;
const MAX_NAME: usize = 120;
/// Um projeto maior que isto aparece incompleto, para não atrasar cada pedido.
const MAX_ENTRIES: usize = 5_000;

impl FileTools {
    /// O que há no projeto, para o modelo não começar às cegas: linguagem, como
    /// conferir e arquivos. Os nomes são dados, não instruções.
    #[must_use]
    pub fn overview(&self) -> String {
        let limits = RunLimits {
            is_cancelled: &|| false,
            time_left: Duration::MAX,
        };
        let found = self
            .workspace
            .walk(".", MAX_ENTRIES, limits)
            .unwrap_or_else(|error| {
                tracing::warn!(error = error.message, "no project overview");
                crate::walk::Found::default()
            });
        let files = found
            .entries
            .into_iter()
            .filter(|(_, kind)| *kind == Kind::File)
            .map(|(path, _)| path)
            .collect();
        describe(files, found.incomplete)
    }
}

fn describe(mut files: Vec<String>, incomplete: bool) -> String {
    let mut text = String::new();
    // Escrever em `String` não falha.
    for (language, check, is_present) in [
        (
            "Rust",
            "cargo test",
            files.iter().any(|path| named(path, "Cargo.toml")),
        ),
        (
            "Go",
            "go vet ./... and go test ./...",
            files.iter().any(|path| named(path, "go.mod")),
        ),
        (
            "Python",
            "python3 with the file, or python3 -m unittest",
            files
                .iter()
                .any(|path| Path::new(path).extension().is_some_and(|text| text == "py")),
        ),
        (
            "JavaScript",
            "node --test for tests in *.test.js, or node --check with a file that only runs in \
             a browser page",
            files.iter().any(|path| {
                Path::new(path)
                    .extension()
                    .is_some_and(|text| text == "js" || text == "mjs" || text == "cjs")
            }),
        ),
    ] {
        if is_present {
            let _ = writeln!(text, "language: {language}; check it with: {check}");
        }
    }
    if files.is_empty() {
        return text + "the project has no files yet\n";
    }
    // Os mais perto da raiz dizem mais sobre o projeto.
    files.sort_by_key(|path| path.matches('/').count());
    let hidden = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    files.sort();
    text.push_str("files:\n");
    for path in files {
        let short: String = path.chars().take(MAX_NAME).collect();
        // Um nome com quebra de linha não pode parecer outra coisa.
        let _ = writeln!(text, "{}", short.escape_debug());
    }
    if hidden > 0 || incomplete {
        text.push_str("and others; use list_files to see them\n");
    }
    text
}

fn named(path: &str, name: &str) -> bool {
    Path::new(path).file_name().is_some_and(|file| file == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(files: &[&str]) -> String {
        describe(files.iter().map(|file| (*file).to_owned()).collect(), false)
    }

    #[test]
    fn languages_come_from_the_files() {
        let text = of(&["api/go.mod", "Cargo.toml", "a\nb.txt"]);
        assert!(text.starts_with("language: Rust; check it with: cargo test\nlanguage: Go;"));
        assert!(text.ends_with("files:\nCargo.toml\na\\nb.txt\napi/go.mod\n"));
        assert!(of(&["x/a.py"]).starts_with("language: Python;"));
        assert!(of(&["index.html", "x/a.js"]).starts_with("language: JavaScript;"));
        assert_eq!(of(&["leia.md"]), "files:\nleia.md\n");
        assert_eq!(of(&[]), "the project has no files yet\n");
    }

    #[test]
    fn a_large_project_is_cut_keeping_what_is_near_the_root() {
        let mut files: Vec<String> = (0..100).map(|n| format!("a/b/c{n}")).collect();
        files.push("z.txt".to_owned());
        files.push("x".repeat(500));
        let text = describe(files, false);
        assert!(text.contains("\nz.txt\n") && text.ends_with("use list_files to see them\n"));
        assert_eq!(text.lines().count(), MAX_FILES + 2);
        assert!(text.lines().all(|line| line.len() <= MAX_NAME));
        assert!(describe(vec!["a".to_owned()], true).contains("and others"));
    }
}

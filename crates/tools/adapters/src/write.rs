use std::io::{self, Write};
use std::path::Path;

use cap_std::fs::{OpenOptions, Permissions};
use jarvis_kernel::{ActionId, ErrorCode, ToolError};
use jarvis_tools_core::ToolOutput;

use crate::brackets;
use crate::file_tools::{EditArguments, FileTools};
use crate::find;
use crate::test_lock;
use crate::workspace::{exists, io_error, refuse};

fn done(text: String) -> ToolOutput {
    ToolOutput {
        text,
        truncated: false,
        artifact: None,
    }
}

impl FileTools {
    fn check_size(&self, content: &str) -> Result<(), ToolError> {
        if u64::try_from(content.len()).unwrap_or(u64::MAX) > self.limits.max_file_bytes {
            return Err(refuse(
                ErrorCode::TooLarge,
                format!(
                    "the content is larger than {} bytes",
                    self.limits.max_file_bytes
                ),
            ));
        }
        Ok(())
    }

    pub(crate) fn create(
        &self,
        action: ActionId,
        path: &str,
        content: &str,
    ) -> Result<ToolOutput, ToolError> {
        self.check_size(content)?;
        self.workspace.refuse_repository(Path::new(path))?;
        let dir = &self.workspace.dir;
        let new_directories = Path::new(path)
            .ancestors()
            .skip(1)
            .filter(|parent| !parent.as_os_str().is_empty() && dir.metadata(parent).is_err())
            .map(Path::to_owned)
            .collect::<Vec<_>>();
        if let Some(parent) = Path::new(path).parent()
            && !parent.as_os_str().is_empty()
        {
            dir.create_dir_all(parent)
                .map_err(|error| io_error(&error))?;
        }
        // Falha se o arquivo aparecer neste meio-tempo: nunca sobrescreve.
        let mut file = dir
            .open_with(path, OpenOptions::new().write(true).create_new(true))
            .map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => exists(),
                _ => io_error(&error),
            })?;
        let written = file
            .write_all(content.as_bytes())
            .and_then(|()| file.sync_all());
        if let Err(error) = written {
            // Um arquivo pela metade é pior que nenhum.
            let _ = dir.remove_file(path);
            return Err(io_error(&error));
        }
        // Nada foi perdido: sem o registro, só não dá para desfazer sozinho.
        if let Err(error) = self.history.created(
            action,
            &self.workspace,
            path,
            content.as_bytes(),
            new_directories.into_iter().rev().collect(),
        ) {
            tracing::warn!(%error, "the new file is not in the history");
        }
        self.tests.created(path, content);
        self.seen.whole(path, content);
        let mut text = format!("created {path} with {} lines\n", content.lines().count());
        if let Some((module, parent)) = self.undeclared_module(path) {
            text.push_str(&format!(
                "note: this file is not compiled until {parent} has: mod {module}; \
                 and what other files use from it must be pub\n"
            ));
        }
        Ok(done(text))
    }

    /// Um `.rs` novo fica de fora da compilação até alguém o declarar. Devolve o
    /// módulo e o arquivo que deveria declará-lo.
    fn undeclared_module(&self, path: &str) -> Option<(String, String)> {
        let path = Path::new(path);
        let name = path.file_name()?.to_str()?.strip_suffix(".rs")?;
        let directory = path.parent()?;
        if !directory.starts_with("src") || directory.starts_with("src/bin") {
            return None;
        }
        // `mod.rs` é declarado pelo nome da pasta dele.
        let (module, directory) = match name {
            "main" | "lib" if directory == Path::new("src") => return None,
            "mod" => (directory.file_name()?.to_str()?, directory.parent()?),
            _ => (name, directory),
        };
        let parents = if directory == Path::new("src") {
            vec![directory.join("main.rs"), directory.join("lib.rs")]
        } else {
            vec![directory.join("mod.rs"), directory.with_extension("rs")]
        };
        let declaration = format!("mod {module};");
        let mut parent = None;
        for file in parents {
            let Ok(text) = self
                .workspace
                .read_text(file.to_str()?, self.limits.max_file_bytes)
            else {
                continue;
            };
            if text.contains(&declaration) {
                return None;
            }
            parent = parent.or_else(|| file.to_str().map(str::to_owned));
        }
        Some((module.to_owned(), parent?))
    }

    pub(crate) fn edit(
        &self,
        action: ActionId,
        path: &str,
        wanted: &EditArguments,
        accepted: bool,
    ) -> Result<ToolOutput, ToolError> {
        let (current, permissions) = self.changeable(path)?;
        let (edited, exact) = replaced(path, &current, wanted)?;
        if let Some(problem) = brackets::problem(path, &current, &edited, &wanted.old) {
            return Err(refuse(ErrorCode::InvalidArguments, problem));
        }
        self.store(action, path, (&current, &edited), permissions, accepted)?;
        if self.seen.knows(path, &current) {
            self.seen.whole(path, &edited);
        }
        Ok(done(if exact {
            format!("edited {path}\n")
        } else {
            format!("edited {path}; the old text matched only without counting spaces\n")
        }))
    }

    /// Só quem viu a versão atual inteira pode substituí-la.
    pub(crate) fn check_seen(&self, path: &str) -> Result<(), ToolError> {
        let known = self.seen.has(path)
            && self
                .workspace
                .read_text(path, self.limits.max_file_bytes)
                .is_ok_and(|current| self.seen.knows(path, &current));
        if known { Ok(()) } else { Err(exists()) }
    }

    pub(crate) fn overwrite(
        &self,
        action: ActionId,
        path: &str,
        content: &str,
        accepted: bool,
    ) -> Result<ToolOutput, ToolError> {
        let (current, permissions) = self.changeable(path)?;
        if !self.seen.knows(path, &current) {
            return Err(exists());
        }
        let content = same_breaks(&current, content);
        if content == current {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "the file already has exactly this content; do not repeat this write",
            ));
        }
        self.store(action, path, (&current, &content), permissions, accepted)?;
        self.seen.whole(path, &content);
        Ok(done(format!(
            "replaced {path}: it had {} lines, now it has {}\n",
            current.lines().count(),
            content.lines().count()
        )))
    }

    /// O conteúdo atual de um arquivo que se pode mudar.
    fn changeable(&self, path: &str) -> Result<(String, Permissions), ToolError> {
        self.workspace.refuse_repository(Path::new(path))?;
        let current = self.workspace.read_text(path, self.limits.max_file_bytes)?;
        let permissions = self
            .workspace
            .dir
            .metadata(path)
            .map_err(|error| io_error(&error))?
            .permissions();
        // Trocar o arquivo por outro contornaria a proteção contra escrita.
        if permissions.readonly() {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "this file is read-only",
            ));
        }
        Ok((current, permissions))
    }

    /// Guarda a versão anterior e grava a nova.
    fn store(
        &self,
        action: ActionId,
        path: &str,
        (current, edited): (&str, &str),
        permissions: Permissions,
        accepted: bool,
    ) -> Result<(), ToolError> {
        self.check_size(edited)?;
        if !accepted && self.tests.is_broken(path, current, edited) {
            return Err(refuse(
                ErrorCode::Unavailable,
                "the file changed while the action was being authorized; try again",
            ));
        }
        self.history
            .before_edit(
                action,
                &self.workspace,
                path,
                current.as_bytes(),
                edited.as_bytes(),
            )
            .map_err(|error| {
                tracing::error!(%error, "snapshot failed; the file was not edited");
                refuse(
                    ErrorCode::Unavailable,
                    "the previous version could not be saved, so nothing was changed",
                )
            })?;
        self.replace(action, path, edited, permissions)
            .map_err(|error| io_error(&error))?;
        self.tests.edited(path, current, edited, accepted);
        Ok(())
    }

    /// Um erro aqui não importa: a edição vai falhar igual, e dizer por quê.
    pub(crate) fn changes_tests(
        &self,
        path: &str,
        change: impl FnOnce(&str) -> Result<String, ToolError>,
    ) -> bool {
        // Só abre, antes da autorização, o que pode ser teste.
        if !test_lock::may_have_tests(path) || (self.workspace.is_secret)(path) {
            return false;
        }
        self.workspace
            .read_text(path, self.limits.max_file_bytes)
            .and_then(|current| {
                let edited = change(&current)?;
                Ok(self.tests.is_broken(path, &current, &edited))
            })
            .unwrap_or(false)
    }

    /// Grava ao lado e troca de uma vez: quem ler vê a versão antiga inteira ou
    /// a nova inteira.
    fn replace(
        &self,
        action: ActionId,
        path: &str,
        content: &str,
        permissions: Permissions,
    ) -> io::Result<()> {
        let dir = &self.workspace.dir;
        let temporary = Path::new(path).with_file_name(format!(".jarvis-{action}.tmp"));
        let mut file =
            dir.open_with(&temporary, OpenOptions::new().write(true).create_new(true))?;
        file.set_permissions(permissions)
            .and_then(|()| file.write_all(content.as_bytes()))
            .and_then(|()| file.sync_all())
            .and_then(|()| dir.rename(&temporary, dir, path))
            .inspect_err(|_| {
                let _ = dir.remove_file(&temporary);
            })
    }
}

/// O modelo escreve `\n` mesmo quando o arquivo usa `\r\n`.
pub(crate) fn same_breaks(current: &str, content: &str) -> String {
    if current.contains("\r\n") && !content.contains('\r') {
        content.replace('\n', "\r\n")
    } else {
        content.to_owned()
    }
}

/// O arquivo depois da edição, e se `old` foi achado exatamente igual.
pub(crate) fn replaced(
    path: &str,
    current: &str,
    wanted: &EditArguments,
) -> Result<(String, bool), ToolError> {
    let EditArguments { old, new, .. } = wanted;
    let new = &if one_line_strings(path) {
        brackets::escape_breaks(new)
    } else {
        new.clone()
    };
    if current.trim().is_empty() && old.trim().is_empty() {
        Ok((new.clone(), true))
    } else if wanted.all {
        Ok((replace_all(current, old, new)?, true))
    } else {
        replace_once(current, old, new, spaces_matter(path))
    }
}

/// Nestas linguagens, aspas nunca passam do fim da linha: seria erro.
fn one_line_strings(path: &str) -> bool {
    let extension = Path::new(path).extension().and_then(|text| text.to_str());
    matches!(
        extension,
        Some("go" | "js" | "jsx" | "ts" | "tsx" | "c" | "h" | "cpp" | "java")
    )
}

/// Nestes arquivos, o recuo muda o significado.
fn spaces_matter(path: &str) -> bool {
    let path = Path::new(path);
    let extension = path.extension().and_then(|text| text.to_str());
    matches!(extension, Some("py" | "yaml" | "yml" | "mk" | "md"))
        || path.file_name().is_some_and(|name| name == "Makefile")
}

/// Troca todos os lugares. Um nome só conta inteiro: `Cliente` não muda
/// `ClienteNovo`.
fn replace_all(text: &str, old: &str, new: &str) -> Result<String, ToolError> {
    let in_name = |c: char| c.is_alphanumeric() || c == '_';
    let is_name = !old.is_empty() && old.chars().all(in_name);
    let mut edited = String::with_capacity(text.len());
    let mut copied = 0;
    if !old.trim().is_empty() && old != new {
        for (at, _) in text.match_indices(old) {
            let (before, after) = (text.get(..at), text.get(at + old.len()..));
            let is_part = before.is_some_and(|text| text.ends_with(in_name))
                || after.is_some_and(|text| text.starts_with(in_name));
            if !(is_name && is_part) {
                edited.push_str(text.get(copied..at).unwrap_or_default());
                edited.push_str(new);
                copied = at + old.len();
            }
        }
    }
    if copied == 0 {
        return Err(refuse(
            ErrorCode::NotFound,
            "there is nothing to change with these old and new; nothing was changed",
        ));
    }
    edited.push_str(text.get(copied..).unwrap_or_default());
    Ok(edited)
}

/// Troca o único lugar onde `old` aparece. Se não aparecer igual, aceita um
/// único lugar que só difira em espaços. O segundo valor diz se era igual.
fn replace_once(
    text: &str,
    old: &str,
    new: &str,
    spaces_matter: bool,
) -> Result<(String, bool), ToolError> {
    if old.trim().is_empty() {
        return Err(refuse(
            ErrorCode::InvalidArguments,
            "old must not be empty; nothing was changed. Call read_file, then call edit_file \
             again with old being all the lines that the new code replaces",
        ));
    }
    if old == new {
        return Err(refuse(
            ErrorCode::InvalidArguments,
            "old and new are equal, so there is nothing to change; do not repeat this edit",
        ));
    }
    // O modelo escreve `\n` mesmo quando o arquivo usa `\r\n`.
    let windows = text.contains("\r\n") && !old.contains('\r');
    let adapt = |part: &str| {
        if windows {
            part.replace('\n', "\r\n")
        } else {
            part.to_owned()
        }
    };
    if let Some(edited) = replace_exact(text, &adapt(old), &adapt(new))? {
        return Ok((edited, true));
    }
    // Às vezes ele escapa duas vezes, e a quebra de linha chega como `\` e `n`.
    let (old, new) = if old.contains("\\n") && !old.contains('\n') {
        let unescape = |part: &str| part.replace("\\n", "\n").replace("\\\"", "\"");
        (unescape(old), unescape(new))
    } else {
        (old.to_owned(), new.to_owned())
    };
    if let Some(edited) = replace_exact(text, &adapt(&old), &adapt(&new))? {
        return Ok((edited, true));
    }
    // Ou o contrário: o `\n` de dentro de um texto chega como quebra de linha.
    let escaped = (brackets::escape_breaks(&old), brackets::escape_breaks(&new));
    if let Some(edited) = replace_exact(text, &adapt(&escaped.0), &adapt(&escaped.1))? {
        return Ok((edited, true));
    }
    for (old, new) in [(&old, &new), (&escaped.0, &escaped.1)] {
        if !spaces_matter && let Some(place) = find::ignoring_spaces(text, old) {
            let mut edited = text.to_owned();
            edited.replace_range(place, &adapt(new.trim()));
            return Ok((edited, false));
        }
    }
    let hint = find::closest(text, &old).map_or_else(
        || "Call read_file, then call edit_file again with text copied from it".to_owned(),
        |lines| format!("Call edit_file again now, with old being exactly these lines:\n{lines}"),
    );
    Err(refuse(
        ErrorCode::NotFound,
        format!("old text not found; nothing was changed. {hint}"),
    ))
}

/// `None` se `old` não aparece; erro se aparece mais de uma vez.
fn replace_exact(text: &str, old: &str, new: &str) -> Result<Option<String>, ToolError> {
    // Conta também os que se sobrepõem, porque qualquer um serviria.
    let places = text
        .char_indices()
        .filter(|(index, _)| text.get(*index..).is_some_and(|rest| rest.starts_with(old)))
        .count();
    match places {
        0 => Ok(None),
        1 => Ok(Some(text.replacen(old, new, 1))),
        _ => Err(refuse(
            ErrorCode::MatchNotUnique,
            format!(
                "old text found {places} times; nothing was changed. To change every one, call \
                 edit_file again now with \"all\": true; to change only one, add the lines around it"
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_only_a_single_match() {
        let code = |text: &str, old: &str, new: &str| {
            replace_once(text, old, new, false)
                .map(|(edited, _)| edited)
                .map_err(|error| error.code)
        };
        assert_eq!(code("a - b", "-", "+"), Ok("a + b".to_owned()));
        assert_eq!(code("é ação", "ação", "x"), Ok("é x".to_owned()));
        assert_eq!(code("a", "b", "c"), Err(ErrorCode::NotFound));
        assert_eq!(code("a a", "a", "c"), Err(ErrorCode::MatchNotUnique));
        assert_eq!(code("aaa", "aa", "c"), Err(ErrorCode::MatchNotUnique));
        assert_eq!(code("a", "", "c"), Err(ErrorCode::InvalidArguments));
        assert_eq!(code("a", "a", "a"), Err(ErrorCode::InvalidArguments));
    }

    #[test]
    fn a_rename_changes_only_whole_names() {
        let all = |text: &str, old: &str, new: &str| replace_all(text, old, new).ok();
        assert_eq!(
            all("Cliente ClienteNovo é_Cliente Cliente;", "Cliente", "Cli").unwrap(),
            "Cli ClienteNovo é_Cliente Cli;"
        );
        assert_eq!(all("a.b()a.b()x", "a.b()", "c").unwrap(), "ccx");
        for (old, new) in [("z", "y"), ("", "y"), ("a", "a"), ("Client", "x")] {
            assert_eq!(all("a Cliente", old, new), None, "{old}");
        }
    }

    #[test]
    fn windows_line_endings_are_kept() {
        assert_eq!(
            replace_once("a\r\nb\r\nc\r\n", "a\nb", "x\ny", false).unwrap(),
            ("x\r\ny\r\nc\r\n".to_owned(), true)
        );
    }

    const MAIN: &str = "fn main() {\n    oi(\"a\");\n}\n";

    #[test]
    fn a_badly_copied_text_is_still_found() {
        let edited = |old: &str, new: &str| replace_once(MAIN, old, new, false).unwrap();
        // Quebra de linha escapada duas vezes.
        assert_eq!(
            edited(r#"fn main() {\n    oi(\"a\");\n}"#, r"fn main() {\n}"),
            ("fn main() {\n}\n".to_owned(), true)
        );
        // O `\\n` de um texto copiado como quebra de linha.
        let print = "a() {\n  p(\"x\\n\")\n}\n";
        for (old, exact) in [("  p(\"x\n\")", true), ("p( \"x\n\" )", false)] {
            assert_eq!(
                replace_once(print, old, "p(\"y\n\")", false).unwrap(),
                (
                    print.replace(if exact { "  p(\"x" } else { "p(\"x" }, "p(\"y"),
                    exact
                )
            );
        }
        // Tudo em uma linha só.
        assert_eq!(
            edited("fn main() { oi(\"a\"); }", "fn b() {\n}\n"),
            ("fn b() {\n}\n".to_owned(), false)
        );
    }

    #[test]
    fn indentation_counts_where_it_has_meaning() {
        let python = "if a:\n    b()\n";
        let error = replace_once(python, "if a: b()", "c()", true).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert!(
            error.message.ends_with("lines:\nif a:"),
            "{}",
            error.message
        );
        for path in ["a.py", "b/c.yml", "Makefile"] {
            assert!(spaces_matter(path), "{path}");
        }
        assert!(!spaces_matter("src/main.rs"));
    }

    #[test]
    fn the_error_shows_what_to_copy() {
        let error = |old: &str| replace_once(MAIN, old, "x", false).unwrap_err().message;
        assert!(error("fn main() -> i32 {").ends_with("lines:\nfn main() {"));
        assert!(error("struct Cliente;").contains("Call read_file"));
        assert!(error(" \n").contains("must not be empty"));
    }
}

use std::io::{self, Write};
use std::path::Path;

use cap_std::fs::{OpenOptions, Permissions};
use jarvis_kernel::{ActionId, ErrorCode, ToolError};
use jarvis_tools_core::ToolOutput;

use crate::file_tools::FileTools;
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

    pub(crate) fn create(&self, path: &str, content: &str) -> Result<ToolOutput, ToolError> {
        self.check_size(content)?;
        self.workspace.refuse_repository(Path::new(path))?;
        let dir = &self.workspace.dir;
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
        Ok(done(format!(
            "created {path} with {} lines\n",
            content.lines().count()
        )))
    }

    pub(crate) fn edit(
        &self,
        action: ActionId,
        path: &str,
        old: &str,
        new: &str,
    ) -> Result<ToolOutput, ToolError> {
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
        let edited = replace_once(&current, old, new)?;
        self.check_size(&edited)?;

        self.snapshots
            .save(action, current.as_bytes())
            .map_err(|error| {
                tracing::error!(%error, "snapshot failed; the file was not edited");
                refuse(
                    ErrorCode::Unavailable,
                    "the previous version could not be saved, so nothing was changed",
                )
            })?;
        self.replace(action, path, &edited, permissions)
            .map_err(|error| io_error(&error))?;
        Ok(done(format!("edited {path}\n")))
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

/// Troca o único lugar onde `old` aparece.
fn replace_once(text: &str, old: &str, new: &str) -> Result<String, ToolError> {
    if old.is_empty() {
        return Err(refuse(ErrorCode::InvalidArguments, "old must not be empty"));
    }
    if old == new {
        return Err(refuse(
            ErrorCode::InvalidArguments,
            "old and new are equal, so there is nothing to change; do not repeat this edit",
        ));
    }
    // O modelo escreve `\n` mesmo quando o arquivo usa `\r\n`.
    let windows = text.contains("\r\n") && !old.contains('\r');
    let (old, new) = if windows {
        (old.replace('\n', "\r\n"), new.replace('\n', "\r\n"))
    } else {
        (old.to_owned(), new.to_owned())
    };
    // Conta também os que se sobrepõem, porque qualquer um serviria.
    let places = text
        .char_indices()
        .filter(|(index, _)| {
            text.get(*index..)
                .is_some_and(|rest| rest.starts_with(&old))
        })
        .count();
    match places {
        1 => Ok(text.replacen(&old, &new, 1)),
        0 => Err(refuse(
            ErrorCode::NotFound,
            "old text not found; read the file and copy the text exactly",
        )),
        _ => Err(refuse(
            ErrorCode::MatchNotUnique,
            format!("old text found {places} times; add more context"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_only_a_single_match() {
        let code = |text: &str, old: &str, new: &str| {
            replace_once(text, old, new).map_err(|error| error.code)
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
    fn windows_line_endings_are_kept() {
        assert_eq!(
            replace_once("a\r\nb\r\nc\r\n", "a\nb", "x\ny").unwrap(),
            "x\r\ny\r\nc\r\n"
        );
    }
}

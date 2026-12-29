use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::Dir;
use nexus_kernel::{Effect, ErrorCode, ToolError};
use nexus_tools_core::Authorized;

/// A pasta do projeto. Todo acesso passa por `Dir`, que não sai dela nem por
/// `..`, nem por link simbólico, nem se um link for trocado durante o acesso.
pub struct Workspace {
    pub(crate) dir: Dir,
    root: String,
    pub(crate) is_secret: fn(&str) -> bool,
}

pub(crate) fn refuse(code: ErrorCode, message: impl Into<String>) -> ToolError {
    ToolError {
        code,
        message: message.into(),
    }
}

/// O detalhe do sistema fica no log; o modelo recebe só o que ajuda a corrigir.
pub(crate) fn io_error(error: &io::Error) -> ToolError {
    use io::ErrorKind::{IsADirectory, NotADirectory, NotFound, PermissionDenied};
    match error.kind() {
        // O `cap-std` avisa a tentativa de fuga assim, sem código do sistema.
        PermissionDenied if error.raw_os_error().is_none() => outside(),
        NotFound => refuse(ErrorCode::NotFound, "no such file or directory"),
        NotADirectory => refuse(
            ErrorCode::NotFound,
            "part of this path is a file, not a directory",
        ),
        IsADirectory => refuse(ErrorCode::InvalidArguments, "this path is a directory"),
        PermissionDenied => refuse(
            ErrorCode::InvalidArguments,
            "the system does not allow access to this file",
        ),
        _ => {
            tracing::error!(%error, "file access failed");
            refuse(ErrorCode::Unavailable, "the file system failed")
        }
    }
}

fn outside() -> ToolError {
    refuse(
        ErrorCode::OutsideWorkspace,
        "this path leaves the workspace; use a path relative to it",
    )
}

impl Workspace {
    /// `is_secret` diz quais arquivos a listagem e a busca não podem mostrar.
    pub fn open(root: &Path, is_secret: fn(&str) -> bool) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let dir = Dir::open_ambient_dir(&root, ambient_authority())?;
        let root = root
            .to_str()
            .ok_or(io::ErrorKind::InvalidFilename)?
            .to_owned();
        Ok(Self {
            dir,
            root,
            is_secret,
        })
    }

    /// Caminho absoluto e canônico, para a política.
    #[must_use]
    pub fn root(&self) -> &str {
        &self.root
    }

    pub(crate) fn relative<'a>(&self, path: &'a str) -> Result<&'a Path, ToolError> {
        if path.starts_with('~') {
            return Err(outside());
        }
        let path = Path::new(path);
        let relative = if path.is_absolute() {
            path.strip_prefix(&self.root).map_err(|_| outside())?
        } else {
            path
        };
        Ok(if relative.as_os_str().is_empty() {
            Path::new(".")
        } else {
            relative
        })
    }

    /// Onde o caminho chega de verdade, com os links resolvidos.
    pub(crate) fn resolve(&self, path: &str) -> Result<String, ToolError> {
        let real = self
            .dir
            .canonicalize(self.relative(path)?)
            .map_err(|error| io_error(&error))?;
        text(&real)
    }

    /// O que declarar à política. Um link chamado `.env` é segredo mesmo que o
    /// arquivo de destino tenha um nome comum.
    pub(crate) fn target(&self, path: &str) -> Result<String, ToolError> {
        let real = self.resolve(path)?;
        Ok(if (self.is_secret)(path) {
            path.to_owned()
        } else {
            declare(real)
        })
    }

    /// Já há um arquivo aqui, mesmo que por um link?
    pub(crate) fn has_file(&self, path: &str) -> bool {
        self.relative(path)
            .and_then(|path| self.dir.metadata(path).map_err(|error| io_error(&error)))
            .is_ok_and(|metadata| metadata.is_file())
    }

    /// Onde um arquivo novo vai ficar: resolve a parte que já existe.
    pub(crate) fn resolve_new(&self, path: &str) -> Result<String, ToolError> {
        let relative = self.relative(path)?;
        if relative
            .components()
            .any(|part| part == Component::ParentDir)
        {
            return Err(outside());
        }
        if self.dir.symlink_metadata(relative).is_ok() {
            return Err(exists());
        }
        for ancestor in relative.ancestors().skip(1) {
            let existing = if ancestor.as_os_str().is_empty() {
                Path::new(".")
            } else {
                ancestor
            };
            match self.dir.canonicalize(existing) {
                Ok(real) => {
                    let rest = relative.strip_prefix(ancestor).unwrap_or(relative);
                    let real = if real == Path::new(".") {
                        PathBuf::new()
                    } else {
                        real
                    };
                    return text(&real.join(rest));
                }
                // Um link quebrado existe, mas não leva a lugar nenhum.
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound
                        && self.dir.symlink_metadata(existing).is_err() => {}
                Err(error) => return Err(io_error(&error)),
            }
        }
        Err(outside())
    }

    /// O caminho que a política autorizou. Se um link mudou desde então, ele já
    /// não é o mesmo arquivo.
    pub(crate) fn authorized(&self, action: &Authorized<'_>) -> Result<String, ToolError> {
        let declared = authorized_path(action)?;
        let path = self.resolve(declared)?;
        if declare(path.clone()) == declared {
            Ok(path)
        } else {
            Err(changed())
        }
    }

    pub(crate) fn authorized_new(&self, action: &Authorized<'_>) -> Result<String, ToolError> {
        let declared = authorized_path(action)?;
        let path = self.resolve_new(declared)?;
        if declare(path.clone()) == declared {
            Ok(path)
        } else {
            Err(changed())
        }
    }

    /// Bytes de um arquivo de texto comum, até `limit`.
    pub(crate) fn read_text(&self, path: &str, limit: u64) -> Result<String, ToolError> {
        let metadata = self.dir.metadata(path).map_err(|error| io_error(&error))?;
        if metadata.is_dir() {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "this path is a directory; use list_files",
            ));
        }
        // Abrir um pipe ou dispositivo poderia travar para sempre.
        if !metadata.is_file() {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "this is not a regular file",
            ));
        }
        let mut bytes = Vec::new();
        self.dir
            .open(path)
            .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
            .map_err(|error| io_error(&error))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
            return Err(refuse(
                ErrorCode::TooLarge,
                format!("the file is larger than {limit} bytes; use search_text"),
            ));
        }
        String::from_utf8(bytes)
            .ok()
            .filter(|text| !text.contains('\0'))
            .ok_or_else(|| {
                refuse(
                    ErrorCode::InvalidArguments,
                    "this is a binary file, not text",
                )
            })
    }
}

pub(crate) fn exists() -> ToolError {
    refuse(
        ErrorCode::InvalidArguments,
        "this file already exists; use edit_file to change it, or read all of it with read_file \
         before replacing it",
    )
}

fn changed() -> ToolError {
    refuse(
        ErrorCode::Unavailable,
        "the path changed while the action was being authorized; try again",
    )
}

fn authorized_path<'a>(action: &'a Authorized<'_>) -> Result<&'a str, ToolError> {
    match action.effects() {
        [Effect::ReadPath(path) | Effect::WritePath(path)]
        | [Effect::WritePath(path), Effect::ChangeTests] => Ok(path),
        _ => Err(refuse(ErrorCode::Internal, "unexpected effects")),
    }
}

/// Para a política, um nome que começa com `~` não é a pasta pessoal.
pub(crate) fn declare(path: String) -> String {
    if path.starts_with('~') {
        format!("./{path}")
    } else {
        path
    }
}

fn text(path: &Path) -> Result<String, ToolError> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        refuse(
            ErrorCode::InvalidArguments,
            "the file name is not valid UTF-8",
        )
    })
}

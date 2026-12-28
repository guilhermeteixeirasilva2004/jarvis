use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cap_std::fs::MetadataExt;
use jarvis_kernel::{ErrorCode, ToolError};

use crate::Workspace;
use crate::workspace::{io_error, refuse};

/// Acima disso não dá para garantir que nada ficou de fora.
const MAX_ENTRIES: usize = 500_000;

/// O que um programa não pode ver ou alterar dentro do projeto.
#[derive(Debug, Default)]
pub(crate) struct Protected {
    /// Cada `.git`, que o programa só pode ler.
    pub(crate) read_only: Vec<PathBuf>,
    pub(crate) hidden_files: Vec<PathBuf>,
    pub(crate) hidden_directories: Vec<PathBuf>,
    /// Identidade de cada `.git`, que não muda se a pasta for movida.
    git_ids: BTreeSet<(u64, u64)>,
}

impl Workspace {
    /// Percorre tudo, inclusive o que o `.gitignore` ignora: é lá que os
    /// segredos costumam estar.
    pub(crate) fn protected(&self) -> Result<Protected, ToolError> {
        let mut protected = Protected::default();
        let mut pending = vec![PathBuf::new()];
        let mut visited = 0_usize;
        while let Some(directory) = pending.pop() {
            let opened = if directory.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &directory
            };
            for entry in self
                .dir
                .read_dir(opened)
                .map_err(|error| io_error(&error))?
            {
                visited += 1;
                if visited > MAX_ENTRIES {
                    return Err(refuse(
                        ErrorCode::Unavailable,
                        "the project has too many files to run commands safely",
                    ));
                }
                let entry = entry.map_err(|error| io_error(&error))?;
                let file_type = entry.file_type().map_err(|error| io_error(&error))?;
                let name = entry.file_name();
                let path = directory.join(&name);
                let is_git = name == ".git";
                if is_git || (self.is_secret)(&name.to_string_lossy()) {
                    // Um link protege o seu destino. Se ele sai do projeto ou
                    // está quebrado, não leva a nada dentro do sandbox.
                    let Ok(real) = self.dir.canonicalize(&path) else {
                        continue;
                    };
                    let metadata = self.dir.metadata(&real).map_err(|error| io_error(&error))?;
                    if is_git {
                        protected.git_ids.insert((metadata.dev(), metadata.ino()));
                        protected.read_only.push(real);
                    } else if metadata.is_dir() {
                        protected.hidden_directories.push(real);
                    } else {
                        protected.hidden_files.push(real);
                    }
                } else if file_type.is_dir() {
                    pending.push(path);
                }
            }
        }
        Ok(protected)
    }

    /// Um `.git` criado por um programa executaria código fora do sandbox no
    /// próximo comando git. Nada é apagado: ele só perde o nome.
    pub(crate) fn disarm_new_git(&self, before: &Protected) -> Result<Vec<String>, ToolError> {
        let mut disarmed = Vec::new();
        let after = self.protected()?;
        for path in after.read_only {
            let metadata = self
                .dir
                .symlink_metadata(&path)
                .map_err(|error| io_error(&error))?;
            if before.git_ids.contains(&(metadata.dev(), metadata.ino())) {
                continue;
            }
            let free = (1..100)
                .map(|number| path.with_file_name(format!("git-blocked-{number}")))
                .find(|name| self.dir.symlink_metadata(name).is_err())
                .ok_or_else(|| refuse(ErrorCode::Unavailable, "could not block a new .git"))?;
            self.dir
                .rename(&path, &self.dir, &free)
                .map_err(|error| io_error(&error))?;
            tracing::warn!("a command created a .git; it was renamed");
            disarmed.push(free.to_string_lossy().into_owned());
        }
        Ok(disarmed)
    }
}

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
    /// Cada `.git` e cada pasta com cara de repositório: o programa só lê.
    pub(crate) read_only: Vec<PathBuf>,
    pub(crate) hidden_files: Vec<PathBuf>,
    pub(crate) hidden_directories: Vec<PathBuf>,
    /// Tudo que se chama `.git`, inclusive link quebrado.
    git_entries: Vec<PathBuf>,
    /// Pastas que o git aceita como repositório mesmo com outro nome.
    repositories: Vec<PathBuf>,
    /// Identidade de cada um, que não muda se for movido.
    git_ids: BTreeSet<(u64, u64)>,
}

/// O que está escondido e a versão de cada um. Um arquivo trocado por outro com o
/// mesmo nome apareceria para quem já estava rodando. Só o número dele não basta: o
/// sistema reaproveita o de um arquivo apagado.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Hidden(Vec<(PathBuf, Option<Version>)>);

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    device: u64,
    inode: u64,
    changed: (i64, i64),
}

impl Protected {
    pub(crate) fn hidden(&self, workspace: &Workspace) -> Hidden {
        let version = |path: &PathBuf| {
            let metadata = workspace.dir.symlink_metadata(path).ok()?;
            Some(Version {
                device: metadata.dev(),
                inode: metadata.ino(),
                changed: (metadata.ctime(), metadata.ctime_nsec()),
            })
        };
        let all = self.hidden_files.iter().chain(&self.hidden_directories);
        let mut all: Vec<_> = all.map(|path| (path.clone(), version(path))).collect();
        all.sort();
        Hidden(all)
    }
}

/// O git trata como repositório qualquer pasta com `HEAD` e, ao lado,
/// `objects` e `refs`, ou `commondir` apontando para eles. O `config` dela pode
/// mandar executar um programa.
fn is_repository(has: impl Fn(&str) -> bool) -> bool {
    has("HEAD") && (has("commondir") || (has("objects") && has("refs")))
}

pub(crate) fn opened(directory: &Path) -> &Path {
    if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    }
}

impl Workspace {
    /// Percorre tudo, inclusive o que o `.gitignore` ignora: é lá que os
    /// segredos costumam estar.
    pub(crate) fn protected(&self) -> Result<Protected, ToolError> {
        let mut protected = Protected::default();
        let mut pending = vec![PathBuf::new()];
        let mut visited = 0_usize;
        while let Some(directory) = pending.pop() {
            if is_repository(|name| self.dir.symlink_metadata(directory.join(name)).is_ok()) {
                protected.git_ids.insert(self.id(&directory)?);
                protected.read_only.push(directory.clone());
                protected.repositories.push(directory.clone());
            }
            for entry in self
                .dir
                .read_dir(opened(&directory))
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
                    if is_git {
                        protected.git_ids.insert(self.id(&path)?);
                        protected.git_entries.push(path.clone());
                    }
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

    fn id(&self, path: &Path) -> Result<(u64, u64), ToolError> {
        let metadata = self
            .dir
            .symlink_metadata(opened(path))
            .map_err(|error| io_error(&error))?;
        Ok((metadata.dev(), metadata.ino()))
    }

    /// Um repositório criado por um programa executaria código fora do sandbox
    /// no próximo comando git. Nada é apagado: as peças só perdem o nome.
    pub(crate) fn disarm_new_git(&self, before: &Protected) -> Result<Vec<String>, ToolError> {
        let after = self.protected()?;
        let mut disarmed = Vec::new();
        // Sem `HEAD`, a pasta deixa de ser um repositório, tenha o nome que tiver.
        for directory in after.repositories.iter().chain(&after.git_entries) {
            let head = directory.join("HEAD");
            if !before.git_ids.contains(&self.id(directory)?)
                && self.dir.symlink_metadata(&head).is_ok()
            {
                disarmed.push(self.take_name(&head)?);
            }
        }
        for path in &after.git_entries {
            if !before.git_ids.contains(&self.id(path)?) {
                disarmed.push(self.take_name(path)?);
            }
        }
        if !disarmed.is_empty() {
            tracing::warn!("a command created a git repository; it was disarmed");
        }
        Ok(disarmed)
    }

    fn take_name(&self, path: &Path) -> Result<String, ToolError> {
        let free = (1..100)
            .map(|number| path.with_file_name(format!("git-blocked-{number}")))
            .find(|name| self.dir.symlink_metadata(name).is_err())
            .ok_or_else(|| refuse(ErrorCode::Unavailable, "could not block a new .git"))?;
        self.dir
            .rename(path, &self.dir, &free)
            .map_err(|error| io_error(&error))?;
        Ok(free.to_string_lossy().into_owned())
    }

    /// Recusa escrever em um repositório, ou criar a peça que faltava para uma
    /// pasta virar um. `path` já vem sem links.
    pub(crate) fn refuse_repository(&self, path: &Path) -> Result<(), ToolError> {
        for directory in path.ancestors().skip(1) {
            let inside = path.strip_prefix(directory).unwrap_or(path);
            let created = inside.components().next().map(|part| part.as_os_str());
            if is_repository(|name| {
                created == Some(name.as_ref())
                    || self.dir.symlink_metadata(directory.join(name)).is_ok()
            }) {
                return Err(refuse(
                    ErrorCode::DeniedByPolicy,
                    "this directory is, or would become, a git repository; its files cannot be written",
                ));
            }
        }
        Ok(())
    }
}

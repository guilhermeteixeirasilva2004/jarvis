use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cap_std::fs::{MetadataExt, OpenOptions, Permissions, PermissionsExt};

use super::{Change, Content, History, Record, State, store, tree};
use crate::Workspace;

/// Uma ação que dá para desfazer.
#[derive(Debug)]
pub struct Undo {
    record: PathBuf,
    pub title: String,
    pub when: SystemTime,
    /// O Jarvis caiu no meio: não dá para separar o que o comando mudou do que
    /// mudou depois.
    pub interrupted: bool,
    pub steps: Vec<UndoStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoStep {
    change: Change,
    /// Por que este item vai ficar como está.
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Alguém mexeu depois da ação. Desfazer apagaria esse trabalho.
    ChangedLater,
    Secret,
    LostCopy,
    Failed,
}

impl UndoStep {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.change.path
    }

    /// Desfazer apaga o que a ação criou.
    #[must_use]
    pub const fn deletes(&self) -> bool {
        self.change.before.is_none()
    }
}

impl History {
    /// A última ação neste projeto que ainda não foi desfeita.
    pub fn last_action(&self, workspace: &Workspace) -> io::Result<Option<Undo>> {
        for path in self.records()? {
            let record: Record = match serde_json::from_slice(&fs::read(&path)?) {
                Ok(record) => record,
                Err(error) => {
                    tracing::warn!(%error, "unreadable history record");
                    continue;
                }
            };
            if record.project != workspace.root() {
                continue;
            }
            let interrupted = matches!(record.content, Content::Before(_));
            let changes = match record.content {
                Content::Changes(changes) => changes,
                Content::Before(before) => {
                    let protected = workspace
                        .protected()
                        .map_err(|error| io::Error::other(error.message))?;
                    let known = self.load_index(workspace);
                    let now = tree::Tree::read(workspace, &protected, &known, None)?;
                    tree::changes(&before, &now.files())
                }
            };
            let steps: Vec<_> = changes
                .into_iter()
                .filter_map(|change| self.step(workspace, change).transpose())
                .collect::<io::Result<_>>()?;
            if steps.is_empty() {
                // Tudo já está como antes.
                retire(&path)?;
                continue;
            }
            return Ok(Some(Undo {
                when: fs::metadata(&path)?.modified()?,
                record: path,
                title: record.title,
                interrupted,
                steps,
            }));
        }
        Ok(None)
    }

    /// `None` se já está como era antes.
    fn step(&self, workspace: &Workspace, change: Change) -> io::Result<Option<UndoStep>> {
        let now = state(workspace, &change.path)?;
        if now == change.before {
            return Ok(None);
        }
        let is_secret = [&change.before, &change.after]
            .into_iter()
            .any(|state| *state == Some(State::Secret));
        let problem = if is_secret {
            Some(Problem::Secret)
        } else if now != change.after {
            Some(Problem::ChangedLater)
        } else if let Some(State::File { hash, .. }) = &change.before {
            let found = File::open(self.content(hash)).and_then(store::hash_of);
            (!found.is_ok_and(|found| found == *hash)).then_some(Problem::LostCopy)
        } else {
            None
        };
        Ok(Some(UndoStep { change, problem }))
    }

    /// Desfaz o que dá. Devolve o que ficou como estava, com o motivo.
    pub fn undo(&self, workspace: &Workspace, action: Undo) -> io::Result<Vec<UndoStep>> {
        let mut left = Vec::new();
        // Primeiro apaga, de dentro para fora; depois recria, de fora para dentro.
        let (deleted, restored): (Vec<_>, Vec<_>) =
            action.steps.into_iter().partition(UndoStep::deletes);
        for mut step in deleted.into_iter().rev().chain(restored) {
            if step.problem.is_none() {
                match self.apply(workspace, &step.change) {
                    Ok(()) => continue,
                    // Uma pasta criada pela ação que ganhou outros arquivos fica.
                    Err(error)
                        if step.deletes() && error.kind() == io::ErrorKind::DirectoryNotEmpty =>
                    {
                        step.problem = Some(Problem::ChangedLater);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "one item could not be undone");
                        step.problem = Some(Problem::Failed);
                    }
                }
            }
            left.push(step);
        }
        retire(&action.record)?;
        Ok(left)
    }

    pub(super) fn apply(&self, workspace: &Workspace, change: &Change) -> io::Result<()> {
        let (dir, path) = (&workspace.dir, change.path.as_path());
        real_parents(workspace, path)?;
        let remove = || match dir.symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() => dir.remove_dir(path),
            Ok(_) => dir.remove_file(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
        match &change.before {
            None => remove(),
            Some(State::Directory) => {
                remove()?;
                dir.create_dir(path)
            }
            Some(State::Link(target)) => {
                remove()?;
                dir.symlink_contents(target, path)
            }
            Some(State::File { hash, mode }) => {
                let temporary = path.with_file_name(format!(".jarvis-{hash}.tmp"));
                let mut options = OpenOptions::new();
                let mut file = dir.open_with(&temporary, options.write(true).create_new(true))?;
                let copied = store::copy_hashing(File::open(self.content(hash))?, &mut file)
                    .and_then(|found| {
                        if found == *hash {
                            Ok(())
                        } else {
                            Err(io::ErrorKind::InvalidData.into())
                        }
                    })
                    .and_then(|()| file.set_permissions(Permissions::from_mode(*mode)))
                    .and_then(|()| file.sync_all())
                    .and_then(|()| {
                        // Um arquivo não substitui uma pasta.
                        if dir.symlink_metadata(path).is_ok_and(|old| old.is_dir()) {
                            dir.remove_dir(path)?;
                        }
                        dir.rename(&temporary, dir, path)
                    });
                copied.inspect_err(|_| {
                    let _ = dir.remove_file(&temporary);
                })
            }
            Some(State::Secret) => Err(io::ErrorKind::Unsupported.into()),
        }
    }
}

/// Cria as pastas que faltam. Uma que virou link levaria a outro lugar.
fn real_parents(workspace: &Workspace, path: &Path) -> io::Result<()> {
    let mut parents: Vec<_> = path.ancestors().skip(1).collect();
    parents.pop();
    for parent in parents.into_iter().rev() {
        match workspace.dir.symlink_metadata(parent) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(io::ErrorKind::NotADirectory.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                workspace.dir.create_dir(parent)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Como o caminho está agora. Não passa por links.
fn state(workspace: &Workspace, path: &Path) -> io::Result<Option<State>> {
    use io::ErrorKind::{NotADirectory, NotFound};
    let has_link = path.ancestors().skip(1).any(|parent| {
        workspace
            .dir
            .symlink_metadata(parent)
            .is_ok_and(|metadata| metadata.is_symlink())
    });
    if has_link {
        return Ok(None);
    }
    let metadata = match workspace.dir.symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if matches!(error.kind(), NotFound | NotADirectory) => return Ok(None),
        Err(error) => return Err(error),
    };
    let name = path.file_name().unwrap_or_default();
    Ok(Some(if (workspace.is_secret)(&name.to_string_lossy()) {
        State::Secret
    } else if metadata.is_dir() {
        State::Directory
    } else if metadata.is_symlink() {
        State::Link(workspace.dir.read_link_contents(path)?)
    } else {
        State::File {
            hash: store::hash_of(workspace.dir.open(path)?)?,
            mode: metadata.mode() & 0o777,
        }
    }))
}

/// Não aparece mais para desfazer, mas só some no prazo da limpeza.
fn retire(record: &Path) -> io::Result<()> {
    fs::rename(record, record.with_extension("undone"))
}

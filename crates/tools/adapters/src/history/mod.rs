//! O que cada ação mudou no projeto e como voltar atrás. Fica fora do projeto,
//! onde nenhum comando alcança.

mod prune;
mod store;
mod tree;
mod undo;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cap_std::fs::MetadataExt;
use jarvis_kernel::ActionId;
use serde::{Deserialize, Serialize};

use crate::Workspace;
use crate::protect::Protected;
use crate::test_lock;
use tree::{Files, Tree};

pub use undo::{Problem, Undo, UndoStep};

/// Acima disso, copiar demoraria demais antes de cada comando.
const MAX_PROJECT_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_PROJECT_FILES: usize = 50_000;

/// Como algo estava em um momento.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Directory,
    Link(PathBuf),
    /// O conteúdo fica guardado à parte, com o hash como nome.
    File {
        hash: String,
        mode: u32,
    },
    /// Existe, mas o conteúdo nunca é copiado.
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Change {
    pub(crate) path: PathBuf,
    pub(crate) before: Option<State>,
    pub(crate) after: Option<State>,
}

/// Uma ação, em disco. O nome do arquivo é o ID dela.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    project: String,
    /// Ferramenta e alvo, para mostrar.
    title: String,
    content: Content,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Content {
    /// Gravado antes de o comando começar. Só sobra se o Jarvis cair no meio.
    Before(Files),
    Changes(Vec<Change>),
}

pub struct History {
    dir: PathBuf,
    pub max_project_bytes: u64,
    /// A última cópia falhou, então a próxima ação precisa perguntar.
    failed: Cell<bool>,
    last: RefCell<Option<Summary>>,
}

/// Uma cópia pronta, à espera do fim do comando.
pub(crate) struct Before {
    id: ActionId,
    record: Record,
    tree: Tree,
}

/// O que um comando mudou, para mostrar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub created: Vec<PathBuf>,
    pub modified: Vec<PathBuf>,
    pub deleted: Vec<PathBuf>,
    /// Testes que o comando mudou e que voltaram a ser como eram.
    pub restored: Vec<PathBuf>,
}

impl History {
    pub fn open(dir: &Path) -> io::Result<Self> {
        store::create_private(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            max_project_bytes: MAX_PROJECT_BYTES,
            failed: Cell::new(false),
            last: RefCell::default(),
        })
    }

    /// Dá para copiar o projeto antes de um comando? Só olha os tamanhos.
    pub(crate) fn can_copy(&self, workspace: &Workspace, protected: &Protected) -> bool {
        if self.failed.take() {
            return false;
        }
        tree::list(workspace, protected).is_ok_and(|entries| {
            let bytes: u64 = entries.values().map(|entry| entry.size).sum();
            entries.len() <= MAX_PROJECT_FILES
                && bytes <= self.max_project_bytes
                && entries.keys().all(|path| path.to_str().is_some())
        })
    }

    /// `Ok` quer dizer que dá para voltar a este ponto.
    pub(crate) fn before(
        &self,
        id: ActionId,
        title: String,
        workspace: &Workspace,
        protected: &Protected,
    ) -> io::Result<Before> {
        self.copy(id, title, workspace, protected)
            .inspect_err(|_| self.failed.set(true))
    }

    fn copy(
        &self,
        id: ActionId,
        title: String,
        workspace: &Workspace,
        protected: &Protected,
    ) -> io::Result<Before> {
        let known = self.load_index(workspace);
        let tree = Tree::read(workspace, protected, &known, Some(self))?;
        self.save_index(workspace, &tree)?;
        let record = Record {
            project: workspace.root().to_owned(),
            title,
            content: Content::Before(tree.files()),
        };
        self.save_record(id, &record)?;
        Ok(Before { id, record, tree })
    }

    /// Compara com a cópia e guarda só o que mudou. Sem `may_change_tests`, os
    /// testes que já existiam voltam.
    pub(crate) fn after(
        &self,
        before: Before,
        workspace: &Workspace,
        protected: &Protected,
        may_change_tests: bool,
    ) -> io::Result<Summary> {
        let Before {
            id,
            mut record,
            tree,
        } = before;
        let now = Tree::read(workspace, protected, &tree.0, None)?;
        let mut changes = tree::changes(&tree.files(), &now.files());
        let mut restored = Vec::new();
        if !may_change_tests {
            restored = self.restore_tests(workspace, &changes);
        }
        if !restored.is_empty() {
            let now = Tree::read(workspace, protected, &tree.0, None)?;
            changes = tree::changes(&tree.files(), &now.files());
        }
        let summary = Summary {
            restored,
            ..Summary::of(&changes)
        };
        if changes.is_empty() {
            self.remove_record(id)?;
        } else {
            record.content = Content::Changes(changes);
            self.save_record(id, &record)?;
        }
        *self.last.borrow_mut() = Some(summary.clone());
        Ok(summary)
    }

    /// Devolve os que voltaram. Os outros seguem na lista do que mudou.
    fn restore_tests(&self, workspace: &Workspace, changes: &[Change]) -> Vec<PathBuf> {
        let is_broken = |change: &&Change| {
            let (Some(path), Some(State::File { hash, .. })) =
                (change.path.to_str(), &change.before)
            else {
                return false;
            };
            if !test_lock::may_have_tests(path) {
                return false;
            }
            let Ok(before) = fs::read(self.content(hash)) else {
                return false;
            };
            let after = match change.after {
                Some(State::File { .. }) => workspace.dir.read(path).unwrap_or_default(),
                _ => Vec::new(),
            };
            let text = String::from_utf8_lossy;
            test_lock::changed(path, &text(&before), &text(&after))
        };
        changes
            .iter()
            .filter(is_broken)
            .filter(|change| {
                self.apply(workspace, change)
                    .inspect_err(|error| tracing::error!(%error, "a test was not put back"))
                    .is_ok()
            })
            .map(|change| change.path.clone())
            .collect()
    }

    /// O que o último comando mudou. Só devolve uma vez.
    pub fn take_last(&self) -> Option<Summary> {
        self.last.borrow_mut().take()
    }

    /// Guarda a versão anterior de um arquivo que vai ser editado.
    pub(crate) fn before_edit(
        &self,
        id: ActionId,
        workspace: &Workspace,
        path: &str,
        old: &[u8],
        new: &[u8],
    ) -> io::Result<()> {
        let mode = workspace.dir.metadata(path)?.mode() & 0o777;
        self.save_content(old)?;
        let file = |content: &[u8]| {
            Some(State::File {
                hash: store::hash(content),
                mode,
            })
        };
        self.save_changes(
            id,
            workspace,
            format!("edit_file {path}"),
            vec![Change {
                path: path.into(),
                before: file(old),
                after: file(new),
            }],
        )
    }

    /// Guarda que um arquivo e as pastas acima dele são novos.
    pub(crate) fn created(
        &self,
        id: ActionId,
        workspace: &Workspace,
        path: &str,
        content: &[u8],
        new_directories: Vec<PathBuf>,
    ) -> io::Result<()> {
        let mode = workspace.dir.metadata(path)?.mode() & 0o777;
        let new = |path: PathBuf, state| Change {
            path,
            before: None,
            after: Some(state),
        };
        let mut changes: Vec<Change> = new_directories
            .into_iter()
            .map(|directory| new(directory, State::Directory))
            .collect();
        let hash = store::hash(content);
        changes.push(new(path.into(), State::File { hash, mode }));
        self.save_changes(id, workspace, format!("write_file {path}"), changes)
    }

    fn save_changes(
        &self,
        id: ActionId,
        workspace: &Workspace,
        title: String,
        changes: Vec<Change>,
    ) -> io::Result<()> {
        let record = Record {
            project: workspace.root().to_owned(),
            title,
            content: Content::Changes(changes),
        };
        self.save_record(id, &record)
    }
}

impl Summary {
    fn of(changes: &[Change]) -> Self {
        let mut summary = Self::default();
        for change in changes {
            let list = match (&change.before, &change.after) {
                (None, _) => &mut summary.created,
                (_, None) => &mut summary.deleted,
                _ => &mut summary.modified,
            };
            list.push(change.path.clone());
        }
        summary
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.created.is_empty()
            && self.modified.is_empty()
            && self.deleted.is_empty()
            && self.restored.is_empty()
    }
}

/// Para o modelo, em inglês e curto.
impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MAX_SHOWN: usize = 10;
        for (what, paths) in [
            ("the program created", &self.created),
            ("the program modified", &self.modified),
            ("the program deleted", &self.deleted),
            (
                "commands cannot change existing tests, so these were put back",
                &self.restored,
            ),
        ] {
            if paths.is_empty() {
                continue;
            }
            write!(f, "[{what}:")?;
            for path in paths.iter().take(MAX_SHOWN) {
                write!(f, " {:?}", path.display().to_string())?;
            }
            if paths.len() > MAX_SHOWN {
                write!(f, " and {} more", paths.len() - MAX_SHOWN)?;
            }
            writeln!(f, "]")?;
        }
        Ok(())
    }
}

type Known = BTreeMap<PathBuf, tree::Node>;

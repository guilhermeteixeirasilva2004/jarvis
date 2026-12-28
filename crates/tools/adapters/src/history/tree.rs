//! O projeto inteiro em um momento.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cap_std::fs::MetadataExt;
use serde::{Deserialize, Serialize};

use super::{Change, History, Known, State, store};
use crate::Workspace;
use crate::protect::{Protected, opened};

pub(super) type Files = BTreeMap<PathBuf, State>;

/// Duas escritas neste intervalo podem ter a mesma hora no disco.
const CLOCK_STEP: Duration = Duration::from_millis(50);

/// Muda sempre que o conteúdo muda. Um programa consegue forjar a hora da
/// última escrita, mas não a `ctime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Stamp {
    inode: u64,
    size: u64,
    seconds: i64,
    nanoseconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Node {
    pub(super) state: State,
    /// Só quando dá para confiar nele depois.
    stamp: Option<Stamp>,
}

pub(super) struct Tree(pub(super) Known);

/// O que existe, sem ler nenhum conteúdo.
pub(super) struct Entry {
    kind: Kind,
    pub(super) size: u64,
    mode: u32,
    stamp: Stamp,
}

enum Kind {
    Directory,
    Link,
    File,
    Secret,
}

/// Pastas que uma ferramenta gera de novo. Só o nome não basta: `target` também
/// pode ser uma pasta de código.
fn is_generated(workspace: &Workspace, path: &Path) -> bool {
    let has = |name: &str| workspace.dir.symlink_metadata(path.join(name)).is_ok();
    match path.file_name().and_then(|name| name.to_str()) {
        Some("node_modules" | "__pycache__") => true,
        Some("target") => has("CACHEDIR.TAG"),
        Some(".venv" | "venv") => has("pyvenv.cfg"),
        _ => false,
    }
}

pub(super) fn list(
    workspace: &Workspace,
    protected: &Protected,
) -> io::Result<BTreeMap<PathBuf, Entry>> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(directory) = pending.pop() {
        // Um repositório git o comando só lê.
        if protected.read_only.contains(&directory) {
            continue;
        }
        for entry in workspace.dir.read_dir(opened(&directory))? {
            let entry = entry?;
            let name = entry.file_name();
            let path = directory.join(&name);
            if name == ".git" || protected.read_only.contains(&path) {
                continue;
            }
            let metadata = workspace.dir.symlink_metadata(&path)?;
            let is_secret = (workspace.is_secret)(&name.to_string_lossy())
                || protected.hidden_files.contains(&path)
                || protected.hidden_directories.contains(&path);
            let kind = if is_secret {
                Kind::Secret
            } else if metadata.is_dir() {
                if is_generated(workspace, &path) {
                    continue;
                }
                pending.push(path.clone());
                Kind::Directory
            } else if metadata.is_symlink() {
                Kind::Link
            } else if metadata.is_file() {
                Kind::File
            } else {
                // Pipes e soquetes não têm conteúdo para guardar.
                continue;
            };
            let size = if matches!(kind, Kind::File) {
                metadata.size()
            } else {
                0
            };
            let entry = Entry {
                kind,
                size,
                mode: metadata.mode() & 0o777,
                stamp: Stamp {
                    inode: metadata.ino(),
                    size: metadata.size(),
                    seconds: metadata.ctime(),
                    nanoseconds: metadata.ctime_nsec(),
                },
            };
            entries.insert(path, entry);
        }
    }
    Ok(entries)
}

impl Tree {
    /// Relê só o que mudou desde `known`. Com `copies`, guarda também o conteúdo.
    pub(super) fn read(
        workspace: &Workspace,
        protected: &Protected,
        known: &Known,
        copies: Option<&History>,
    ) -> io::Result<Self> {
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut nodes = Known::new();
        for (path, entry) in list(workspace, protected)? {
            let state = match entry.kind {
                Kind::Directory => State::Directory,
                Kind::Secret => State::Secret,
                Kind::Link => State::Link(workspace.dir.read_link_contents(&path)?),
                Kind::File => {
                    let same = known
                        .get(&path)
                        .filter(|node| node.stamp == Some(entry.stamp))
                        .and_then(|node| match &node.state {
                            State::File { hash, .. } => Some(hash.clone()),
                            _ => None,
                        })
                        .filter(|hash| {
                            copies.is_none_or(|history| history.has_content(hash, entry.size))
                        });
                    let hash = match (same, copies) {
                        (Some(hash), _) => hash,
                        (None, Some(history)) => {
                            history.copy_content(workspace.dir.open(&path)?)?
                        }
                        (None, None) => store::hash_of(workspace.dir.open(&path)?)?,
                    };
                    State::File {
                        hash,
                        mode: entry.mode,
                    }
                }
            };
            let changed_at = Duration::new(
                u64::try_from(entry.stamp.seconds).unwrap_or(u64::MAX),
                u32::try_from(entry.stamp.nanoseconds).unwrap_or(0),
            );
            let is_settled = changed_at.saturating_add(CLOCK_STEP) < started;
            let stamp = is_settled.then_some(entry.stamp);
            nodes.insert(path, Node { state, stamp });
        }
        Ok(Self(nodes))
    }

    pub(super) fn files(&self) -> Files {
        self.0
            .iter()
            .map(|(path, node)| (path.clone(), node.state.clone()))
            .collect()
    }
}

pub(super) fn changes(before: &Files, after: &Files) -> Vec<Change> {
    let mut paths: Vec<_> = before.keys().chain(after.keys()).collect();
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .filter(|path| before.get(*path) != after.get(*path))
        .map(|path| Change {
            path: path.clone(),
            before: before.get(path).cloned(),
            after: after.get(path).cloned(),
        })
        .collect()
}

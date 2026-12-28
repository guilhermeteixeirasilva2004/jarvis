//! Conteúdos e registros em disco. O nome de cada conteúdo é o hash dele.

use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jarvis_kernel::ActionId;
use sha2::{Digest, Sha256};

use super::{History, Known, Record};
use crate::Workspace;
use crate::history::tree::Tree;

pub(super) const CONTENTS: &str = "contents";
pub(super) const RECORDS: &str = "records";
pub(super) const INDEXES: &str = "indexes";
pub(super) const TEMPORARY: &str = "tmp";
const RECORD: &str = "json";

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) fn create_private(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().fold(String::new(), |mut text, byte| {
        // Escrever em `String` não falha.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub(super) fn hash(content: &[u8]) -> String {
    hex(&Sha256::digest(content))
}

pub(super) fn hash_of(from: impl Read) -> io::Result<String> {
    copy_hashing(from, &mut io::sink())
}

/// Copia e devolve o hash do que passou.
pub(super) fn copy_hashing(mut from: impl Read, to: &mut impl Write) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let read = from.read(&mut buffer)?;
        let Some(part) = buffer.get(..read).filter(|part| !part.is_empty()) else {
            return Ok(hex(&hasher.finalize()));
        };
        hasher.update(part);
        to.write_all(part)?;
    }
}

impl History {
    /// Só a pasta principal pode ser recriada: se ela sumiu, algo está errado.
    fn subdirectory(&self, name: &str) -> io::Result<PathBuf> {
        let dir = self.dir.join(name);
        match DirBuilder::new().mode(0o700).create(&dir) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
            _ => Ok(dir),
        }
    }

    fn temporary(&self) -> io::Result<(PathBuf, File)> {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}-{number}.{TEMPORARY}", std::process::id());
        let path = self.dir.join(name);
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?;
        Ok((path, file))
    }

    /// O nome definitivo só aparece com o conteúdo completo.
    fn write(&self, content: &[u8], to: &Path) -> io::Result<()> {
        let (path, mut file) = self.temporary()?;
        file.write_all(content)
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&path, to))
            .inspect_err(|_| {
                let _ = fs::remove_file(&path);
            })?;
        to.parent()
            .map_or(Ok(()), |parent| File::open(parent)?.sync_all())
    }

    pub(super) fn content(&self, hash: &str) -> PathBuf {
        self.dir.join(CONTENTS).join(hash)
    }

    /// O tamanho pega uma cópia cortada por falta de energia.
    pub(super) fn has_content(&self, hash: &str, size: u64) -> bool {
        fs::metadata(self.content(hash)).is_ok_and(|metadata| metadata.len() == size)
    }

    pub(super) fn save_content(&self, content: &[u8]) -> io::Result<()> {
        let to = self.subdirectory(CONTENTS)?.join(hash(content));
        self.write(content, &to)
    }

    /// Sem esperar o disco a cada arquivo, que seria lento demais. Uma cópia
    /// perdida em uma queda de energia é percebida pelo hash ao desfazer.
    pub(super) fn copy_content(&self, from: impl Read) -> io::Result<String> {
        let contents = self.subdirectory(CONTENTS)?;
        let (path, mut file) = self.temporary()?;
        copy_hashing(from, &mut file)
            .and_then(|hash| fs::rename(&path, contents.join(&hash)).map(|()| hash))
            .inspect_err(|_| {
                let _ = fs::remove_file(&path);
            })
    }

    fn record(&self, id: ActionId) -> PathBuf {
        self.dir.join(RECORDS).join(format!("{id}.{RECORD}"))
    }

    pub(super) fn save_record(&self, id: ActionId, record: &Record) -> io::Result<()> {
        self.subdirectory(RECORDS)?;
        self.write(&serde_json::to_vec(record)?, &self.record(id))
    }

    pub(super) fn remove_record(&self, id: ActionId) -> io::Result<()> {
        fs::remove_file(self.record(id))
    }

    /// Registros que ainda podem ser desfeitos, do mais novo ao mais velho.
    pub(super) fn records(&self) -> io::Result<Vec<PathBuf>> {
        let mut records: Vec<_> = files(&self.dir.join(RECORDS))?
            .into_iter()
            .filter(|path| path.extension().is_some_and(|text| text == RECORD))
            .collect();
        records.sort_by(|a, b| b.cmp(a));
        Ok(records)
    }

    fn index(&self, workspace: &Workspace) -> PathBuf {
        let name = hash(workspace.root().as_bytes());
        self.dir.join(INDEXES).join(name)
    }

    /// Sem índice, ou com um estragado, tudo é copiado de novo.
    pub(super) fn load_index(&self, workspace: &Workspace) -> Known {
        fs::read(self.index(workspace))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    pub(super) fn save_index(&self, workspace: &Workspace, tree: &Tree) -> io::Result<()> {
        self.subdirectory(INDEXES)?;
        self.write(&serde_json::to_vec(&tree.0)?, &self.index(workspace))
    }
}

/// Arquivos de uma pasta. Uma que ainda não existe está vazia.
pub(super) fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    match fs::read_dir(dir) {
        Ok(entries) => entries.map(|entry| Ok(entry?.path())).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(error) => Err(error),
    }
}

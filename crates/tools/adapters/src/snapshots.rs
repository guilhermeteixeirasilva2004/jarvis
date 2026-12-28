use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use jarvis_kernel::{ActionId, Timestamp};

use crate::expire;

/// Versão anterior de cada arquivo editado, fora do projeto. O nome é o ID da
/// ação; o caminho do arquivo está na auditoria, com o mesmo ID.
pub struct Snapshots(PathBuf);

impl Snapshots {
    pub fn open(dir: &Path) -> io::Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        Ok(Self(dir.to_owned()))
    }

    /// Apaga o que é de antes de `cutoff`. Devolve quantos apagou.
    pub fn delete_before(&self, cutoff: Timestamp) -> io::Result<usize> {
        expire::delete_before(&self.0, cutoff)
    }

    /// `Ok` quer dizer que a cópia já está no disco.
    pub(crate) fn save(&self, action: ActionId, content: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.0.join(action.to_string()))?;
        file.write_all(content)?;
        file.sync_all()?;
        File::open(&self.0)?.sync_all()
    }
}

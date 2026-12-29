use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jarvis_kernel::Timestamp;
use sha2::{Digest, Sha256};

use crate::expire;

/// Saídas completas de comandos. O nome de cada uma é o SHA-256 do conteúdo.
pub struct Artifacts(PathBuf);

impl Artifacts {
    pub fn open(dir: &Path) -> io::Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        Ok(Self(dir.to_owned()))
    }

    /// Apaga o que é de antes de `cutoff`. Devolve quantos apagou.
    pub fn delete_before(&self, cutoff: Timestamp) -> io::Result<usize> {
        expire::delete_before(&self.0, cutoff)
    }

    pub(crate) fn save(&self, content: &[u8]) -> io::Result<String> {
        let mut name = String::with_capacity(64);
        for byte in Sha256::digest(content) {
            // Escrever em `String` não falha.
            let _ = write!(name, "{byte:02x}");
        }
        let path = self.0.join(&name);
        if path.exists() {
            // O prazo de guarda conta do último uso.
            File::open(&path)?.set_modified(SystemTime::now())?;
            return Ok(name);
        }
        // Só ganha o nome definitivo depois de completo.
        let temporary = self.0.join(format!("{name}.tmp"));
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)?;
        File::open(&self.0)?.sync_all()?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn using_an_artifact_again_restarts_its_term() {
        let dir = std::env::temp_dir().join(format!("jarvis-artifacts-{}", std::process::id()));
        let artifacts = Artifacts::open(&dir).unwrap();
        let name = artifacts.save(b"saida").unwrap();
        let file = File::open(dir.join(&name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(artifacts.save(b"saida").unwrap(), name);
        assert_eq!(
            artifacts.delete_before(Timestamp::from_millis(1)).unwrap(),
            0
        );
        file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(
            artifacts.delete_before(Timestamp::from_millis(1)).unwrap(),
            1
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}

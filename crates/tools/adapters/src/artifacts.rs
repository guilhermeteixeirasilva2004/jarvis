use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Saídas completas de comandos. O nome de cada uma é o SHA-256 do conteúdo.
pub struct Artifacts(PathBuf);

impl Artifacts {
    pub fn open(dir: &Path) -> io::Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        Ok(Self(dir.to_owned()))
    }

    pub(crate) fn save(&self, content: &[u8]) -> io::Result<String> {
        let mut name = String::with_capacity(64);
        for byte in Sha256::digest(content) {
            // Escrever em `String` não falha.
            let _ = write!(name, "{byte:02x}");
        }
        let path = self.0.join(&name);
        if path.exists() {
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

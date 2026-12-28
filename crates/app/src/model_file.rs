//! Confere o SHA-256 do modelo. Ler 5 GB leva vários segundos, então o
//! resultado vale enquanto o arquivo não mudar.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum ModelFileError {
    #[error("não consegui ler o modelo {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("o modelo {0} não tem o SHA-256 da configuração; baixe de novo ou corrija")]
    Mismatch(PathBuf),
}

/// `stamp` guarda a última conferência aprovada.
pub fn verify(path: &Path, sha256: &str, stamp: &Path) -> Result<(), ModelFileError> {
    let read_error = |source| ModelFileError::Read {
        path: path.to_owned(),
        source,
    };
    let mut file = File::open(path).map_err(read_error)?;
    let approved = approval(&file, sha256).map_err(read_error)?;
    if fs::read_to_string(stamp).is_ok_and(|saved| saved == approved) {
        return Ok(());
    }
    if hash(&mut file).map_err(read_error)? != sha256 {
        return Err(ModelFileError::Mismatch(path.to_owned()));
    }
    // Sem o carimbo a próxima partida só fica mais lenta.
    if let Err(error) = save(stamp, &approved) {
        tracing::warn!(%error, "could not remember the model check");
    }
    Ok(())
}

/// Identidade do arquivo no disco. O `ctime` muda em qualquer alteração e não
/// pode ser forjado por um programa comum, ao contrário do `mtime`.
fn approval(file: &File, sha256: &str) -> io::Result<String> {
    let metadata = file.metadata()?;
    Ok(format!(
        "{sha256} {} {} {} {}.{}\n",
        metadata.dev(),
        metadata.ino(),
        metadata.size(),
        metadata.ctime(),
        metadata.ctime_nsec()
    ))
}

fn hash(file: &mut File) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        let Some(bytes) = buffer.get(..read).filter(|bytes| !bytes.is_empty()) else {
            break;
        };
        hasher.update(bytes);
    }
    let mut text = String::with_capacity(64);
    for byte in hasher.finalize() {
        // Escrever em `String` não falha.
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

fn save(stamp: &Path, text: &str) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(stamp)?
        .write_all(text.as_bytes())
}

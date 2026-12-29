//! A impressão digital de cada ferramenta externa quando o usuário a aceitou. Um
//! servidor que se comporta bem hoje pode mudar a descrição amanhã.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) struct Pins {
    file: PathBuf,
    known: BTreeMap<String, String>,
}

/// Do que o servidor disse, e não do que sobrou depois de simplificar.
pub(super) fn fingerprint(tool: &Value) -> String {
    let parts = ["name", "description", "inputSchema"].map(|field| tool.get(field));
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(json!(parts).to_string()) {
        // Escrever em `String` não falha.
        let _ = write!(hash, "{byte:02x}");
    }
    hash
}

impl Pins {
    pub(super) fn open(file: &Path) -> io::Result<Self> {
        let known = match fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            file: file.to_owned(),
            known,
        })
    }

    pub(super) fn get(&self, tool: &str) -> Option<&str> {
        self.known.get(tool).map(String::as_str)
    }

    pub(super) fn set(&mut self, tool: &str, fingerprint: &str) {
        self.known.insert(tool.to_owned(), fingerprint.to_owned());
    }

    pub(super) fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.file.parent() {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let temporary = self.file.with_extension("tmp");
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(&self.known)?)?;
        file.sync_all()?;
        fs::rename(&temporary, &self.file)
    }
}

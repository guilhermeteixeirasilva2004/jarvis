use std::fs::File;
use std::io::{self, Read};
use std::sync::Mutex;

use jarvis_agent_core::Randomness;

/// Bytes de `/dev/urandom`.
#[derive(Debug)]
pub struct SystemRandom(Mutex<File>);

impl SystemRandom {
    pub fn open() -> io::Result<Self> {
        Ok(Self(Mutex::new(File::open("/dev/urandom")?)))
    }
}

impl Randomness for SystemRandom {
    fn bytes(&self) -> [u8; 10] {
        let mut bytes = [0; 10];
        let mut file = match self.0.lock() {
            Ok(file) => file,
            Err(poisoned) => poisoned.into_inner(),
        };
        // `/dev/urandom` já aberto não falha no Linux. Se falhasse, o ID ainda
        // teria a hora, e o banco recusa IDs repetidos.
        if let Err(error) = file.read_exact(&mut bytes) {
            tracing::error!(%error, "could not read random bytes");
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_reads_differ() {
        let random = SystemRandom::open().unwrap();
        assert_ne!(random.bytes(), random.bytes());
    }
}

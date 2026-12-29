//! Substituir um arquivo inteiro só é seguro para quem o viu inteiro: um modelo
//! pequeno perde partes do que não leu.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// A última versão de cada arquivo que o modelo leu ou escreveu por completo.
#[derive(Default)]
pub struct Seen(RefCell<BTreeMap<String, u64>>);

fn digest(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

impl Seen {
    pub(crate) fn whole(&self, path: &str, content: &str) {
        self.0.borrow_mut().insert(path.to_owned(), digest(content));
    }

    /// Evita abrir, antes da autorização, um arquivo que nunca foi lido.
    pub(crate) fn has(&self, path: &str) -> bool {
        self.0.borrow().contains_key(path)
    }

    /// Falso também se alguém mudou o arquivo depois.
    pub(crate) fn knows(&self, path: &str, content: &str) -> bool {
        self.0.borrow().get(path) == Some(&digest(content))
    }
}

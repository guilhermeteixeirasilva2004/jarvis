use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jarvis_kernel::Timestamp;

use super::store::{CONTENTS, INDEXES, RECORDS, TEMPORARY, files};
use super::{Content, History, Known, Record, State};
use crate::expire;

/// Um registro ou índice, e os conteúdos de que ele precisa.
struct Holder {
    path: PathBuf,
    modified: SystemTime,
    contents: BTreeSet<String>,
}

impl History {
    /// Apaga o que venceu e, se ainda passar de `max_bytes`, o mais antigo.
    /// Devolve quantas ações deixaram de poder ser desfeitas.
    pub fn prune(&self, cutoff: Timestamp, max_bytes: u64) -> io::Result<usize> {
        // Cópias soltas, de quando só as edições eram guardadas.
        expire::delete_before(&self.dir, cutoff)?;
        let cutoff = UNIX_EPOCH + Duration::from_millis(cutoff.as_millis());
        let mut holders = Vec::new();
        for path in files(&self.dir.join(RECORDS))? {
            holders.push(holder(path, record_contents)?);
        }
        let records = holders.len();
        for path in files(&self.dir.join(INDEXES))? {
            holders.push(holder(path, index_contents)?);
        }
        holders.sort_by_key(|holder| std::cmp::Reverse(holder.modified));

        let mut kept = BTreeSet::new();
        let mut kept_records = 0;
        let mut bytes = 0;
        let mut is_full = false;
        for holder in holders {
            let new: Vec<_> = holder.contents.difference(&kept).cloned().collect();
            let size: u64 = new.iter().map(|hash| self.size(hash)).sum();
            // Sem buraco no meio: desfazer anda do mais novo ao mais velho.
            is_full = is_full || bytes + size > max_bytes;
            if is_full || holder.modified < cutoff {
                fs::remove_file(&holder.path)?;
                continue;
            }
            bytes += size;
            kept.extend(new);
            if holder.path.starts_with(self.dir.join(RECORDS)) {
                kept_records += 1;
            }
        }
        for path in files(&self.dir.join(CONTENTS))? {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !kept.contains(name.as_ref()) {
                fs::remove_file(&path)?;
            }
        }
        for path in files(&self.dir)? {
            if path.extension().is_some_and(|text| text == TEMPORARY) {
                fs::remove_file(&path)?;
            }
        }
        Ok(records - kept_records)
    }

    fn size(&self, hash: &str) -> u64 {
        fs::metadata(self.content(hash)).map_or(0, |metadata| metadata.len())
    }
}

fn holder(path: PathBuf, read: fn(&Path) -> io::Result<BTreeSet<String>>) -> io::Result<Holder> {
    Ok(Holder {
        modified: fs::metadata(&path)?.modified()?,
        contents: read(&path)?,
        path,
    })
}

fn hash(state: State) -> Option<String> {
    match state {
        State::File { hash, .. } => Some(hash),
        _ => None,
    }
}

/// Um arquivo ilegível não segura nada, e some no prazo.
fn record_contents(path: &Path) -> io::Result<BTreeSet<String>> {
    let Ok(record) = serde_json::from_slice::<Record>(&fs::read(path)?) else {
        return Ok(BTreeSet::new());
    };
    Ok(match record.content {
        Content::Before(files) => files.into_values().filter_map(hash).collect(),
        Content::Changes(changes) => changes
            .into_iter()
            .filter_map(|change| hash(change.before?))
            .collect(),
    })
}

fn index_contents(path: &Path) -> io::Result<BTreeSet<String>> {
    let index: Known = serde_json::from_slice(&fs::read(path)?).unwrap_or_default();
    Ok(index
        .into_values()
        .filter_map(|node| hash(node.state))
        .collect())
}

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use jarvis_kernel::Timestamp;

/// Apaga os arquivos de `dir` alterados antes de `cutoff`. Não entra em pastas
/// nem segue links. Devolve quantos apagou.
pub(crate) fn delete_before(dir: &Path, cutoff: Timestamp) -> io::Result<usize> {
    let cutoff = UNIX_EPOCH + Duration::from_millis(cutoff.as_millis());
    let mut deleted = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let metadata = entry.metadata()?;
        if metadata.is_file() && metadata.modified()? < cutoff {
            fs::remove_file(entry.path())?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn only_old_files_are_deleted() {
        let dir = std::env::temp_dir().join(format!("jarvis-expire-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("pasta")).unwrap();
        for (name, seconds) in [("velho", 9), ("limite", 10), ("novo", 11)] {
            let file = File::create(dir.join(name)).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        }
        let pasta = File::open(dir.join("pasta")).unwrap();
        pasta.set_modified(UNIX_EPOCH).unwrap();
        assert_eq!(
            delete_before(&dir, Timestamp::from_millis(10_000)).unwrap(),
            1
        );
        let mut left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["limite", "novo", "pasta"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}

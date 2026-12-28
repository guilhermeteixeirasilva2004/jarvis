use std::fs;
use std::path::{Path, PathBuf};

use jarvis_tools_core::{MemoryGauge, MemoryUnreadable};

const MODEL_PROCESS: &str = "llama-server";

/// Lê a memória em `/proc`.
pub struct SystemMemory {
    proc: PathBuf,
}

impl Default for SystemMemory {
    fn default() -> Self {
        Self {
            proc: "/proc".into(),
        }
    }
}

impl SystemMemory {
    pub fn total_mb(&self) -> Result<u64, MemoryUnreadable> {
        self.meminfo("MemTotal")
    }

    fn meminfo(&self, field: &str) -> Result<u64, MemoryUnreadable> {
        let text = fs::read_to_string(self.proc.join("meminfo"))
            .map_err(|error| MemoryUnreadable(error.to_string()))?;
        field_mb(&text, field).ok_or_else(|| MemoryUnreadable(format!("`{field}` not found")))
    }

    /// Os pesos do modelo são um arquivo aberto na RAM, e o sistema os conta
    /// como livres. Gastá-los faria o modelo reler o disco a cada palavra.
    fn model_file_mb(&self) -> Result<u64, MemoryUnreadable> {
        let entries =
            fs::read_dir(&self.proc).map_err(|error| MemoryUnreadable(error.to_string()))?;
        Ok(entries
            .flatten()
            .filter_map(|entry| resident_file_mb(&entry.path()))
            .sum())
    }
}

impl MemoryGauge for SystemMemory {
    fn available_mb(&self) -> Result<u64, MemoryUnreadable> {
        Ok(self
            .meminfo("MemAvailable")?
            .saturating_sub(self.model_file_mb()?))
    }
}

/// `None` se não é o modelo, ou se o processo acabou de sair.
fn resident_file_mb(process: &Path) -> Option<u64> {
    let name = fs::read_to_string(process.join("comm")).ok()?;
    if name.trim_end() != MODEL_PROCESS {
        return None;
    }
    field_mb(&fs::read_to_string(process.join("status")).ok()?, "RssFile")
}

/// Valor de uma linha como `MemTotal:   1024 kB`.
fn field_mb(text: &str, field: &str) -> Option<u64> {
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix(field)?.strip_prefix(':'))?;
    let kb: u64 = value.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb / 1_024)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(test: &str, meminfo: &str) -> SystemMemory {
        let proc = std::env::temp_dir().join(format!("jarvis-proc-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&proc);
        fs::create_dir_all(&proc).unwrap();
        fs::write(proc.join("meminfo"), meminfo).unwrap();
        SystemMemory { proc }
    }

    fn process(memory: &SystemMemory, id: &str, name: &str, file_kb: u32) {
        let directory = memory.proc.join(id);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("comm"), format!("{name}\n")).unwrap();
        fs::write(
            directory.join("status"),
            format!("VmRSS:\t9 kB\nRssFile:\t{file_kb} kB\n"),
        )
        .unwrap();
    }

    #[test]
    fn the_weights_of_the_model_are_not_free_memory() {
        let memory = fake(
            "pesos",
            "MemTotal: 16777216 kB\nMemAvailable:    9216000 kB\n",
        );
        assert_eq!(memory.total_mb().unwrap(), 16_384);
        assert_eq!(memory.available_mb().unwrap(), 9_000);
        process(&memory, "10", "firefox", 1_024_000);
        assert_eq!(memory.available_mb().unwrap(), 9_000);
        process(&memory, "11", "llama-server", 4_096_000);
        assert_eq!(memory.available_mb().unwrap(), 5_000);
        process(&memory, "12", "llama-server", 40_960_000);
        assert_eq!(memory.available_mb().unwrap(), 0);
        fs::remove_dir_all(memory.proc).unwrap();
    }

    #[test]
    fn a_strange_reading_is_an_error_and_not_a_number() {
        for bad in [
            "",
            "MemAvailable: 10",
            "MemAvailable: x kB",
            "MemAvailableX: 1 kB",
        ] {
            let memory = fake("estranho", bad);
            assert!(memory.available_mb().is_err(), "{bad}");
            fs::remove_dir_all(memory.proc).unwrap();
        }
        assert!(
            SystemMemory {
                proc: "/nao-existe".into()
            }
            .available_mb()
            .is_err()
        );
    }
}

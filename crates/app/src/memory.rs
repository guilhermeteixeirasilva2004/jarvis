//! O teto de RAM do Jarvis inteiro: o modelo e os comandos, juntos.

use std::fs;
use std::io;

use jarvis_tools_adapters::{SandboxError, limit_slice};

use crate::paths::Paths;

/// Grupo do systemd onde rodam o modelo e os comandos. O `justfile` usa o mesmo.
pub const SLICE: &str = "jarvis.slice";
/// Menos que isso não cabe nem um comando pequeno junto do modelo.
const MIN_CEILING_MB: u64 = 2_048;

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("não consegui ler a memória da máquina: {0}")]
    Read(#[from] io::Error),
    #[error("não consegui limitar a memória do Jarvis: {0}")]
    Limit(#[from] SandboxError),
    #[error(
        "`memory.reserve_mb` deixa menos de {MIN_CEILING_MB} MB para o Jarvis; \
         a máquina tem {total_mb} MB"
    )]
    TooLittle { total_mb: u64 },
}

/// Aplica o teto e o devolve, em MB.
pub fn limit(paths: &Paths, reserve_mb: u32) -> Result<u64, MemoryError> {
    let text = fs::read_to_string("/proc/meminfo")?;
    let total_mb = total_mb(&text).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    let ceiling = ceiling(total_mb, reserve_mb)?;
    limit_slice(SLICE, &paths.runtime, ceiling)?;
    Ok(ceiling)
}

fn total_mb(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb / 1_024)
}

fn ceiling(total_mb: u64, reserve_mb: u32) -> Result<u64, MemoryError> {
    let left = total_mb.saturating_sub(reserve_mb.into());
    if left < MIN_CEILING_MB {
        return Err(MemoryError::TooLittle { total_mb });
    }
    Ok(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ceiling_leaves_the_reserve_for_everything_else() {
        let text = "MemFree: 1 kB\nMemTotal:       15740288 kB\n";
        assert_eq!(total_mb(text), Some(15_371));
        for bad in ["", "MemTotal: 10", "MemTotal: x kB"] {
            assert_eq!(total_mb(bad), None, "{bad}");
        }
        assert_eq!(ceiling(15_371, 4_096).unwrap(), 11_275);
        assert_eq!(ceiling(6_144, 4_096).unwrap(), 2_048);
        for total in [6_143, 100] {
            assert!(matches!(
                ceiling(total, 4_096),
                Err(MemoryError::TooLittle { .. })
            ));
        }
    }
}

//! O teto de RAM do Jarvis inteiro: o modelo e os comandos, juntos.

use jarvis_tools_adapters::{SandboxError, SystemMemory, limit_slice};
use jarvis_tools_core::MemoryUnreadable;

use crate::paths::Paths;

/// Grupo do systemd onde rodam o modelo e os comandos. O `justfile` usa o mesmo.
pub const SLICE: &str = "jarvis.slice";
/// Menos que isso não cabe nem um comando pequeno junto do modelo.
const MIN_CEILING_MB: u64 = 2_048;

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error(transparent)]
    Read(#[from] MemoryUnreadable),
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
    let ceiling = ceiling(SystemMemory::default().total_mb()?, reserve_mb)?;
    limit_slice(SLICE, &paths.runtime, ceiling)?;
    Ok(ceiling)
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

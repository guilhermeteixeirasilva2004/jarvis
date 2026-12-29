use jarvis_kernel::{ErrorCode, ToolError};

/// Abaixo disso, compilar só faria a máquina sofrer.
const MIN_COMMAND_MB: u32 = 1_024;
const MB_PER_JOB: u32 = 768;
/// Com muitos núcleos, compilar em paralelo passaria do limite de processos,
/// que conta também as threads.
const MAX_JOBS: u32 = 8;

#[derive(Debug, thiserror::Error)]
#[error("não consegui ler a memória livre: {0}")]
pub struct MemoryUnreadable(pub String);

/// Quanta RAM a máquina ainda pode dar sem prejudicar o que já está aberto.
pub trait MemoryGauge {
    /// Em MB, já sem a parte do modelo que o sistema conta como livre.
    fn available_mb(&self) -> Result<u64, MemoryUnreadable>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRules {
    /// O máximo de um comando, mesmo com a máquina vazia.
    pub max_mb: u32,
    /// O que fica para o resto da máquina.
    pub reserve_mb: u32,
}

/// O que um comando pode gastar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandBudget {
    pub memory_mb: u32,
    /// Compilações ao mesmo tempo.
    pub jobs: u32,
}

impl MemoryRules {
    /// Só aperta o limite, nunca afrouxa. Sem uma leitura confiável, vale o
    /// mínimo.
    pub fn budget(self, gauge: &dyn MemoryGauge) -> Result<CommandBudget, ToolError> {
        let least = MIN_COMMAND_MB.min(self.max_mb);
        let memory_mb = match gauge.available_mb() {
            Ok(available) => {
                let bytes = u32::try_from(available).map_or(f64::from(u32::MAX), f64::from);
                metrics::gauge!("jarvis_system_free_bytes", "resource" => "ram")
                    .set(bytes * 1_048_576.0);
                let left = available.saturating_sub(self.reserve_mb.into());
                u32::try_from(left).unwrap_or(u32::MAX).min(self.max_mb)
            }
            Err(error) => {
                tracing::warn!(%error, "using the smallest memory limit");
                least
            }
        };
        if memory_mb < least {
            tracing::warn!(memory_mb, least, "not enough memory for a command");
            return Err(ToolError {
                code: ErrorCode::Unavailable,
                message: format!(
                    "the computer is low on memory: a command needs {least} MB and only \
                     {memory_mb} MB can be used now. Do not retry; ask the user to close programs"
                ),
            });
        }
        Ok(CommandBudget {
            memory_mb,
            jobs: (memory_mb / MB_PER_JOB).clamp(1, MAX_JOBS),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Option<u64>);

    impl MemoryGauge for Fixed {
        fn available_mb(&self) -> Result<u64, MemoryUnreadable> {
            self.0.ok_or_else(|| MemoryUnreadable("teste".to_owned()))
        }
    }

    fn budget(available: Option<u64>, max_mb: u32) -> Option<(u32, u32)> {
        let rules = MemoryRules {
            max_mb,
            reserve_mb: 4_096,
        };
        match rules.budget(&Fixed(available)) {
            Ok(budget) => Some((budget.memory_mb, budget.jobs)),
            Err(error) => {
                assert_eq!(error.code, ErrorCode::Unavailable);
                None
            }
        }
    }

    #[test]
    fn plenty_of_memory_gives_the_configured_limit() {
        assert_eq!(budget(Some(9_000), 4_096), Some((4_096, 5)));
        assert_eq!(budget(Some(u64::MAX), 4_096), Some((4_096, 5)));
        assert_eq!(budget(Some(60_000), 32_768), Some((32_768, 8)));
    }

    #[test]
    fn tight_memory_lowers_the_limit_and_the_jobs() {
        assert_eq!(budget(Some(4_096 + 2_000), 4_096), Some((2_000, 2)));
        assert_eq!(budget(Some(4_096 + 1_024), 4_096), Some((1_024, 1)));
    }

    #[test]
    fn below_the_minimum_nothing_runs() {
        assert_eq!(budget(Some(4_096 + 1_023), 4_096), None);
        assert_eq!(budget(Some(0), 4_096), None);
        // Quem configurou menos que o mínimo só precisa do que configurou.
        assert_eq!(budget(Some(4_096 + 512), 512), Some((512, 1)));
        assert_eq!(budget(Some(4_096 + 511), 512), None);
    }

    #[test]
    fn an_unreadable_memory_gives_the_smallest_limit() {
        assert_eq!(budget(None, 4_096), Some((1_024, 1)));
        assert_eq!(budget(None, 512), Some((512, 1)));
    }
}

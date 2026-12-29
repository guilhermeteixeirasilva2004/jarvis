//! Quanto do modelo cabe na placa agora, sem tirar a memória do desktop.

use std::process::Command;

const NVIDIA_SMI: &str = "/usr/bin/nvidia-smi";

/// Quanto um modelo ocupa, com contexto em Q8 (`docs/BACKLOG.md`, seção 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost {
    layers: u64,
    fixed_mb: u64,
    context_kb_per_token: u64,
    /// Parte do arquivo que vai para a placa; o resto fica sempre na RAM.
    file_percent: u64,
}

const QWEN25_7B: Cost = Cost {
    layers: 29,
    fixed_mb: 650,
    context_kb_per_token: 30,
    file_percent: 85,
};
const QWEN35_9B: Cost = Cost {
    layers: 33,
    fixed_mb: 990,
    context_kb_per_token: 19,
    file_percent: 76,
};

impl Cost {
    /// Um modelo que ninguém mediu usa a conta do 7B, só aproximada.
    #[must_use]
    pub fn of(file: &str) -> Self {
        if file.to_ascii_lowercase().starts_with("qwen3.5-9b") {
            QWEN35_9B
        } else {
            QWEN25_7B
        }
    }

    #[must_use]
    pub const fn whole(self, window_tokens: u32) -> Fit {
        Fit {
            window_tokens,
            layers: self.layers,
        }
    }

    const fn needs_mb(self, fit: Fit, file_mb: u64) -> u64 {
        let context_mb = self.context_kb_per_token * fit.window_tokens as u64 / 1_024;
        self.fixed_mb + (file_mb * self.file_percent / 100 + context_mb) * fit.layers / self.layers
    }
}

/// Antes de encolher mais o contexto, tira camadas da placa.
const SMALL_WINDOW: u32 = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub window_tokens: u32,
    pub layers: u64,
}

/// Reduz primeiro o contexto e depois as camadas na placa (`PROJETO.md`, 5.3).
pub fn fit(cost: Cost, window_tokens: u32, file_mb: u64, free_mb: u64, reserve_mb: u32) -> Fit {
    let usable = free_mb.saturating_sub(reserve_mb.into());
    let small = SMALL_WINDOW.min(window_tokens);
    [window_tokens, window_tokens / 4 * 3, window_tokens / 2]
        .into_iter()
        .filter(|window| *window > small)
        .chain([small])
        .map(|window| cost.whole(window))
        .chain((0..cost.layers).rev().map(|layers| Fit {
            window_tokens: small,
            layers,
        }))
        .find(|fit| cost.needs_mb(*fit, file_mb) <= usable)
        .unwrap_or(Fit {
            window_tokens: small,
            layers: 0,
        })
}

/// `None` sem placa ou sem o driver da NVIDIA.
#[must_use]
pub fn free_mb() -> Option<u64> {
    let output = Command::new(NVIDIA_SMI)
        .args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8(output.stdout).ok()?;
    text.lines().next()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_MB: u64 = 4_466;

    #[test]
    fn the_estimate_covers_what_was_measured() {
        for (cost, file_mb, window_tokens, layers, measured) in [
            (QWEN25_7B, FILE_MB, 32_768, 29, 5_372),
            (QWEN25_7B, FILE_MB, 16_384, 29, 4_880),
            (QWEN25_7B, FILE_MB, 8_192, 29, 4_634),
            (QWEN25_7B, FILE_MB, 16_384, 20, 3_588),
            (QWEN25_7B, FILE_MB, 16_384, 10, 2_116),
            (QWEN35_9B, 5_417, 65_536, 33, 6_278),
            (QWEN35_9B, 5_417, 32_768, 33, 5_706),
            (QWEN35_9B, 5_417, 16_384, 33, 5_398),
            (QWEN35_9B, 5_417, 8_192, 33, 5_254),
            (QWEN35_9B, 5_417, 16_384, 20, 3_660),
            (QWEN35_9B, 5_417, 16_384, 10, 2_326),
        ] {
            let fit = Fit {
                window_tokens,
                layers,
            };
            let needs = cost.needs_mb(fit, file_mb);
            assert!(
                (measured..measured + 100).contains(&needs),
                "{needs} {measured}"
            );
        }
    }

    #[test]
    fn each_model_has_its_own_cost() {
        assert_eq!(Cost::of("Qwen3.5-9B-Q4_K_M.gguf"), QWEN35_9B);
        assert_eq!(Cost::of("qwen2.5-coder-7b.gguf"), QWEN25_7B);
        // A tela e o navegador usam ~700 MB dos 8 GB.
        let at = |free| fit(QWEN35_9B, 65_536, 5_417, free, 512);
        assert_eq!(at(7_400), QWEN35_9B.whole(65_536));
        assert_eq!(at(6_600), QWEN35_9B.whole(49_152));
        assert_eq!(at(6_300), QWEN35_9B.whole(32_768));
    }

    #[test]
    fn the_context_shrinks_before_the_layers() {
        let at = |free| {
            let fit = fit(QWEN25_7B, 32_768, FILE_MB, free, 768);
            (fit.window_tokens, fit.layers)
        };
        assert_eq!(at(7_528), (32_768, 29));
        assert_eq!(at(6_100), (24_576, 29));
        assert_eq!(at(5_800), (16_384, 29));
        assert_eq!(at(4_500), (16_384, 20));
        assert_eq!(at(1_000), (16_384, 0));
        assert_eq!(at(0), (16_384, 0));
    }

    #[test]
    fn a_window_that_was_already_small_is_kept() {
        assert_eq!(
            fit(QWEN25_7B, 8_192, FILE_MB, 7_528, 768),
            QWEN25_7B.whole(8_192)
        );
        assert_eq!(fit(QWEN25_7B, 8_192, FILE_MB, 0, 768).window_tokens, 8_192);
    }
}

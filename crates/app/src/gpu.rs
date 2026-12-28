//! Quanto do modelo cabe na placa agora, sem tirar a memória do desktop.

use std::process::Command;

const NVIDIA_SMI: &str = "/usr/bin/nvidia-smi";

/// Medidos em 2026-12-28 com o Qwen2.5-Coder-7B Q4 e contexto em Q8, em seis
/// combinações (`docs/BACKLOG.md`, seção 2). Outro modelo pede outra medição.
const LAYERS: u64 = 29;
const FIXED_MB: u64 = 650;
const CONTEXT_KB_PER_TOKEN: u64 = 30;
/// Parte do arquivo que vai para a placa; o resto fica sempre na RAM.
const FILE_PERCENT: u64 = 85;
/// Antes de encolher mais o contexto, tira camadas da placa.
const SMALL_WINDOW: u32 = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub window_tokens: u32,
    pub layers: u64,
}

impl Fit {
    pub const fn whole(window_tokens: u32) -> Self {
        Self {
            window_tokens,
            layers: LAYERS,
        }
    }

    const fn needs_mb(self, file_mb: u64) -> u64 {
        let context_mb = CONTEXT_KB_PER_TOKEN * self.window_tokens as u64 / 1_024;
        FIXED_MB + (file_mb * FILE_PERCENT / 100 + context_mb) * self.layers / LAYERS
    }
}

/// Reduz primeiro o contexto e depois as camadas na placa (`PROJETO.md`, 5.3).
pub fn fit(window_tokens: u32, file_mb: u64, free_mb: u64, reserve_mb: u32) -> Fit {
    let usable = free_mb.saturating_sub(reserve_mb.into());
    let small = SMALL_WINDOW.min(window_tokens);
    [window_tokens, window_tokens / 4 * 3, window_tokens / 2]
        .into_iter()
        .filter(|window| *window > small)
        .chain([small])
        .map(Fit::whole)
        .chain((0..LAYERS).rev().map(|layers| Fit {
            window_tokens: small,
            layers,
        }))
        .find(|fit| fit.needs_mb(file_mb) <= usable)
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
        for (window_tokens, layers, measured) in [
            (32_768, 29, 5_372),
            (16_384, 29, 4_880),
            (8_192, 29, 4_634),
            (16_384, 20, 3_588),
            (16_384, 10, 2_116),
        ] {
            let needs = Fit {
                window_tokens,
                layers,
            }
            .needs_mb(FILE_MB);
            assert!(
                (measured..measured + 100).contains(&needs),
                "{needs} {measured}"
            );
        }
    }

    #[test]
    fn the_context_shrinks_before_the_layers() {
        let at = |free| {
            let fit = fit(32_768, FILE_MB, free, 768);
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
        assert_eq!(fit(8_192, FILE_MB, 7_528, 768), Fit::whole(8_192));
        assert_eq!(fit(8_192, FILE_MB, 0, 768).window_tokens, 8_192);
    }
}

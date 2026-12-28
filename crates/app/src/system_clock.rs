use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_kernel::{Clock, Timestamp};

#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemClock {
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        // Relógio antes de 1970 vira 1970: a hora sai errada, mas nada quebra.
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Timestamp::from_millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
    }

    fn monotonic(&self) -> Duration {
        self.origin.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_clock_contract() {
        let clock = SystemClock::new();
        let first = clock.monotonic();
        assert!(clock.monotonic() >= first);
        // 2026-01-01: pega unidade trocada, como segundos no lugar de milissegundos.
        assert!(clock.now() > Timestamp::from_millis(1_767_225_600_000));
        assert!(clock.now() < Timestamp::from_millis(32_503_680_000_000));
    }
}

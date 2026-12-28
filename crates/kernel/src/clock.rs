use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::Timestamp;

/// Porta para o tempo. O domínio nunca lê o relógio do sistema.
pub trait Clock: Send + Sync {
    /// Hora do calendário. Pode voltar, se o relógio do sistema for ajustado.
    fn now(&self) -> Timestamp;

    /// Tempo desde uma origem qualquer. Nunca volta; serve para medir duração.
    fn monotonic(&self) -> Duration;
}

/// Relógio de teste: só anda quando mandado.
#[derive(Debug)]
pub struct ManualClock {
    now: AtomicU64,
    monotonic: AtomicU64,
}

impl ManualClock {
    #[must_use]
    pub const fn new(now: Timestamp) -> Self {
        Self {
            now: AtomicU64::new(now.as_millis()),
            monotonic: AtomicU64::new(0),
        }
    }

    pub fn advance(&self, by: Duration) {
        let millis = u64::try_from(by.as_millis()).unwrap_or(u64::MAX);
        self.now.fetch_add(millis, Ordering::Relaxed);
        self.monotonic.fetch_add(millis, Ordering::Relaxed);
    }

    /// Simula o ajuste do relógio do sistema, sem afetar o monotônico.
    pub fn set_now(&self, now: Timestamp) {
        self.now.store(now.as_millis(), Ordering::Relaxed);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_millis(self.now.load(Ordering::Relaxed))
    }

    fn monotonic(&self) -> Duration {
        Duration::from_millis(self.monotonic.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_moves_both_times() {
        let clock = ManualClock::new(Timestamp::from_millis(100));
        clock.advance(Duration::from_millis(50));
        assert_eq!(clock.now(), Timestamp::from_millis(150));
        assert_eq!(clock.monotonic(), Duration::from_millis(50));
    }

    #[test]
    fn monotonic_survives_a_system_clock_change() {
        let clock = ManualClock::new(Timestamp::from_millis(1_000));
        clock.advance(Duration::from_millis(5));
        clock.set_now(Timestamp::from_millis(0));
        assert_eq!(clock.now(), Timestamp::from_millis(0));
        assert_eq!(clock.monotonic(), Duration::from_millis(5));
    }
}

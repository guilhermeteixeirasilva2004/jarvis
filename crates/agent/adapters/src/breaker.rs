use std::time::Duration;

/// Disjuntor: depois de falhas seguidas, recusa na hora por um tempo, em vez de
/// fazer cada tarefa esperar por um servidor que caiu.
#[derive(Debug, Default)]
pub(crate) struct Breaker {
    failures: u32,
    open_until: Option<Duration>,
}

const MAX_FAILURES: u32 = 3;
const OPEN_FOR: Duration = Duration::from_secs(30);

impl Breaker {
    /// Passado o tempo, deixa passar uma tentativa; se falhar, abre de novo.
    pub(crate) fn is_open(&self, now: Duration) -> bool {
        self.open_until.is_some_and(|until| now < until)
    }

    pub(crate) fn succeeded(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn failed(&mut self, now: Duration) {
        self.failures = self.failures.saturating_add(1);
        if self.failures >= MAX_FAILURES {
            self.open_until = Some(now + OPEN_FOR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn opens_after_three_failures_and_retries_after_the_pause() {
        let mut breaker = Breaker::default();
        breaker.failed(at(0));
        breaker.failed(at(1));
        assert!(!breaker.is_open(at(1)));
        breaker.failed(at(2));
        assert!(breaker.is_open(at(31)));
        assert!(!breaker.is_open(at(32)));
        breaker.failed(at(32));
        assert!(breaker.is_open(at(61)));
    }

    #[test]
    fn a_success_clears_the_failures() {
        let mut breaker = Breaker::default();
        breaker.failed(at(0));
        breaker.failed(at(0));
        breaker.succeeded();
        breaker.failed(at(0));
        assert!(!breaker.is_open(at(0)));
    }
}

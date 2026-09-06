//! Breaker статуса (§3.3): 3 подряд неудачи → open (модуль `suspect`, канал `link = down`).

use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    /// Закрыт, без изменения (успех при закрытом или неудача 1–2).
    Closed,
    /// Первый успех после открытого — связь восстановлена.
    JustClosed,
    /// Счётчик неудач n (< 3).
    Counting(u32),
    /// Только что открылся (3-я неудача).
    JustOpened,
    /// Уже открыт.
    Open,
}

#[derive(Debug, Default)]
pub struct Breaker {
    fails: u32,
    opened_at: Option<Instant>,
    last_ok: Option<SystemTime>,
    lenient_until: Option<Instant>,
}

impl Breaker {
    pub fn on_ok(&mut self, now: Instant) -> Transition {
        let was_open = self.is_open();
        self.fails = 0;
        self.opened_at = None;
        self.last_ok = Some(SystemTime::now());
        let _ = now;
        if was_open {
            Transition::JustClosed
        } else {
            Transition::Closed
        }
    }

    pub fn on_fail(&mut self, now: Instant) -> Transition {
        if let Some(until) = self.lenient_until {
            if now < until {
                return Transition::Counting(self.fails);
            }
        }
        let was_open = self.is_open();
        self.fails += 1;
        if self.is_open() {
            if !was_open {
                self.opened_at = Some(now);
                Transition::JustOpened
            } else {
                Transition::Open
            }
        } else {
            Transition::Counting(self.fails)
        }
    }

    pub fn is_open(&self) -> bool {
        self.fails >= 3
    }

    pub fn last_ok(&self) -> Option<SystemTime> {
        self.last_ok
    }

    /// Окно снисхождения после пробуждения (§3.3).
    pub fn set_lenient(&mut self, until: Instant) {
        self.lenient_until = Some(until);
    }

    /// Задержка следующего опроса: base при закрытом, экспонента с потолком 120 с при открытом.
    pub fn next_delay(&self, base: Duration) -> Duration {
        if !self.is_open() {
            base
        } else {
            let extra = self.fails.saturating_sub(3);
            let mult = 1u64 << extra.min(6);
            (base * mult as u32).min(Duration::from_secs(120)).max(base)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_third_fail() {
        let mut b = Breaker::default();
        let n = Instant::now();
        assert_eq!(b.on_fail(n), Transition::Counting(1));
        assert_eq!(b.on_fail(n), Transition::Counting(2));
        assert_eq!(b.on_fail(n), Transition::JustOpened);
        assert!(b.is_open());
        assert_eq!(b.on_fail(n), Transition::Open);
        assert_eq!(b.on_ok(n), Transition::JustClosed);
        assert!(!b.is_open());
        assert_eq!(b.on_ok(n), Transition::Closed);
    }

    #[test]
    fn lenient_window_ignores_fails() {
        let mut b = Breaker::default();
        let n = Instant::now();
        b.set_lenient(n + Duration::from_secs(10));
        for _ in 0..5 {
            assert_eq!(b.on_fail(n), Transition::Counting(0));
        }
        assert!(!b.is_open());
    }

    #[test]
    fn backoff_grows_and_caps() {
        let mut b = Breaker::default();
        let n = Instant::now();
        let base = Duration::from_secs(30);
        for _ in 0..3 {
            b.on_fail(n);
        }
        assert_eq!(b.next_delay(base), Duration::from_secs(30));
        b.on_fail(n);
        assert_eq!(b.next_delay(base), Duration::from_secs(60));
        for _ in 0..10 {
            b.on_fail(n);
        }
        assert_eq!(b.next_delay(base), Duration::from_secs(120));
    }
}

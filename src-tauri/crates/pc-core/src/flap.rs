//! Гистерезис и сводка «мигания» для канала `status` (§3.3).
//!
//! Пульт рассказывал о КАЖДОЙ смене статуса. Loopback на машине владельца рвётся примерно
//! на 4,5 % запросов (замер 10.09.2026 сторожем одного из модулей: мгновенный RST или молчание
//! до таймаута на заведомо живом сервере), агенты ловят это своими пробами и на один опрос
//! переобуваются в `degraded`. Итог за 06–12.09.2026: 1527 из 3133 записей в `seen-events.json`
//! — поштучные `pc:status`, 902 из них у одного модуля.
//!
//! Здесь две защиты. Гистерезис: новое значение должно продержаться `HOLD` опросов подряд,
//! поэтому одиночный отказ пробы («ok → degraded → ok») не рождает ничего. Сводка: если
//! подтверждённых смен за окно набралось `ENTER`, лента получает одну строку «статус мигает»
//! вместо потока, и повторяется она не чаще раза в окно — так же, как сторожа модулей раз
//! в час пишут, сколько миганий пережили.

use std::collections::VecDeque;

use pc_contract::model::Status5;

/// Сколько опросов подряд новый статус должен продержаться, прежде чем станет событием.
pub const HOLD: u32 = 2;
/// Окно наблюдения за миганием.
pub const WINDOW_MS: u64 = 60 * 60 * 1000;
/// Столько подтверждённых смен за окно — и модуль считается мигающим.
pub const ENTER: usize = 6;
/// Не чаще раза в этот срок повторять сводку, пока модуль продолжает мигать.
pub const REPORT_MS: u64 = 60 * 60 * 1000;

/// Что сказать о подтверждённой смене статуса.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Say {
    /// Подтверждённое новое значение.
    pub new: Status5,
    /// Число смен за окно, если пора показать сводку о мигании.
    pub summary: Option<usize>,
    /// Поштучное событие не нужно: модуль мигает, в ленте уже висит сводка.
    pub quiet: bool,
}

#[derive(Debug, Default)]
pub struct StatusGate {
    pending: Option<(Status5, u32)>,
    changes: VecDeque<u64>,
    flapping: bool,
    reported: Option<u64>,
}

impl StatusGate {
    /// Очередное чтение канала. `None` — смены не было или она ещё не подтвердилась.
    pub fn observe(&mut self, prev: Status5, new: Status5, now: u64) -> Option<Say> {
        if prev == new {
            // Вернулось к прежнему — кандидат снимается, смены не было.
            self.pending = None;
            return None;
        }
        let held = match self.pending {
            Some((s, n)) if s == new => n + 1,
            _ => 1,
        };
        if held < HOLD {
            self.pending = Some((new, held));
            return None;
        }
        self.pending = None;
        Some(self.note(new, now))
    }

    /// Мигает ли модуль прямо сейчас — для журнала и диагностики.
    pub fn is_flapping(&self) -> bool {
        self.flapping
    }

    fn note(&mut self, new: Status5, now: u64) -> Say {
        self.changes.push_back(now);
        while self.changes.front().is_some_and(|&t| now.saturating_sub(t) > WINDOW_MS) {
            self.changes.pop_front();
        }
        let n = self.changes.len();
        if n < ENTER {
            self.flapping = false;
            self.reported = None;
            return Say { new, summary: None, quiet: false };
        }
        self.flapping = true;
        let due = self.reported.is_none_or(|t| now.saturating_sub(t) >= REPORT_MS);
        if due {
            self.reported = Some(now);
        }
        Say { new, summary: due.then_some(n), quiet: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: Status5 = Status5::Ok;
    const BAD: Status5 = Status5::Degraded;

    /// Ровное чередование каждый опрос — ровно то, что даёт одиночный отказ пробы у агента.
    #[test]
    fn per_poll_oscillation_says_nothing() {
        let mut g = StatusGate::default();
        for i in 0..50u64 {
            assert_eq!(g.observe(OK, BAD, i * 30_000), None);
            assert_eq!(g.observe(OK, OK, i * 30_000 + 15_000), None);
        }
        assert!(!g.is_flapping());
    }

    #[test]
    fn change_that_holds_is_told() {
        let mut g = StatusGate::default();
        assert_eq!(g.observe(OK, BAD, 0), None, "первое чтение — только кандидат");
        let say = g.observe(OK, BAD, 30_000).expect("второе чтение подтверждает");
        assert_eq!(say, Say { new: BAD, summary: None, quiet: false });
    }

    #[test]
    fn summary_replaces_the_stream_once_flapping() {
        let mut g = StatusGate::default();
        let mut prev = OK;
        let mut told = 0;
        let mut summaries = Vec::new();
        // 20 подтверждённых смен подряд, по две минуты на каждую.
        for i in 0..20u64 {
            let new = if prev == OK { BAD } else { OK };
            let t = i * 120_000;
            assert_eq!(g.observe(prev, new, t), None);
            let say = g.observe(prev, new, t + 60_000).expect("смена подтверждена");
            if let Some(n) = say.summary {
                summaries.push(n);
            }
            if !say.quiet {
                told += 1;
            }
            prev = new;
        }
        assert_eq!(told, ENTER - 1, "поштучно рассказываем только до порога");
        assert_eq!(summaries, vec![ENTER], "и дальше ровно одна сводка за окно");
        assert!(g.is_flapping());
    }

    #[test]
    fn summary_repeats_in_the_next_window() {
        let mut g = StatusGate::default();
        let mut prev = OK;
        let mut summaries = Vec::new();
        // Смена раз в пять минут три часа подряд: окно всё время полное, часы идут.
        for i in 0..36u64 {
            let new = if prev == OK { BAD } else { OK };
            let t = i * 5 * 60_000;
            assert_eq!(g.observe(prev, new, t), None);
            if let Some(n) = g.observe(prev, new, t + 60_000).and_then(|s| s.summary) {
                summaries.push(n);
            }
            prev = new;
        }
        assert_eq!(summaries.len(), 3, "по сводке на каждый час мигания: {summaries:?}");
    }

    #[test]
    fn module_that_calmed_down_is_told_singly_again() {
        let mut g = StatusGate::default();
        let mut prev = OK;
        for i in 0..10u64 {
            let new = if prev == OK { BAD } else { OK };
            let t = i * 120_000;
            g.observe(prev, new, t);
            g.observe(prev, new, t + 60_000);
            prev = new;
        }
        assert!(g.is_flapping());
        // Сутки тишины — окно опустело.
        let quiet_at = 24 * 60 * 60 * 1000;
        let new = if prev == OK { BAD } else { OK };
        assert_eq!(g.observe(prev, new, quiet_at), None);
        let say = g.observe(prev, new, quiet_at + 60_000).expect("смена подтверждена");
        assert_eq!(say, Say { new, summary: None, quiet: false });
        assert!(!g.is_flapping());
    }
}

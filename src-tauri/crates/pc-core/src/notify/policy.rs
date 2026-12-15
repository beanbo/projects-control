//! Правила показа тостов (§3.10) — чистая функция `decide` из семи проверок по порядку (Specification).

use std::time::Duration;

use chrono::NaiveTime;

use pc_contract::model::{Kind, Level};

use crate::store::settings::ToastSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Baseline,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Toast { sound: bool },
    CenterOnly,
    Ignore,
}

#[derive(Clone, Copy)]
pub enum Source {
    Event,
    SelectedCheck,
    QuietSummary,
}

/// Состояние бюджета за текущую минуту.
#[derive(Clone, Copy, Debug, Default)]
pub struct BudgetState {
    pub minute: u64,
    pub count: u32,
}

pub struct PolicyInput<'a> {
    pub source: Source,
    pub kind: Kind,
    pub level: Level,
    pub key: &'a str,
    pub synthetic: bool,
    pub seen: bool,
    pub phase: Phase,
    pub settings: &'a ToastSettings,
    pub now_local: NaiveTime,
    pub toasted_at: Option<u64>,
    pub now_ms: u64,
    pub budget: &'a BudgetState,
}

/// Окно cooldown по паре (synthetic, key): `pc:link`/`pc:actor` → 0, `pc:status` → 10 мин, событие агента → 6 ч.
pub fn cooldown_window(synthetic: bool, key: &str) -> Duration {
    if synthetic {
        match key {
            "pc:status" => Duration::from_secs(10 * 60),
            _ => Duration::ZERO, // pc:link, pc:actor
        }
    } else {
        Duration::from_secs(6 * 60 * 60)
    }
}

/// Включённость типа по формуле макета (`pushEvent`).
pub(super) fn type_enabled(kind: Kind, level: Level, s: &ToastSettings) -> bool {
    (level == Level::Err && s.err) || (kind == Kind::Guard && s.guard) || (level == Level::Warn && s.warn) || (kind == Kind::Biz && s.biz)
}

pub(super) fn in_quiet_hours(t: NaiveTime, start_hour: u8, end_hour: u8) -> bool {
    let start = start_hour.min(23) as u32;
    let end = end_hour.min(23) as u32;
    if start == end {
        return false;
    }
    let h = t.format("%H").to_string().parse::<u32>().unwrap_or(0);
    if start > end {
        h >= start || h < end
    } else {
        h >= start && h < end
    }
}

/// Семь проверок по порядку (§3.10 + «не беспокоить»). Бюджет `> 5 тостов/мин` → CenterOnly.
pub fn decide(i: PolicyInput) -> Decision {
    // 1. seen
    if i.seen {
        return Decision::Ignore;
    }
    // 2. событие агента в Baseline
    if !i.synthetic && i.phase == Phase::Baseline {
        return Decision::CenterOnly;
    }
    // 3. включённость
    let enabled = match i.source {
        Source::Event => !i.settings.selected_checks_only && type_enabled(i.kind, i.level, i.settings),
        Source::SelectedCheck => i.settings.selected_checks_only,
        Source::QuietSummary => i.settings.quiet_hours && i.settings.quiet_summary,
    };
    if !i.settings.enabled || !enabled {
        return Decision::CenterOnly;
    }
    // 4. тихие часы
    if i.settings.quiet_hours && in_quiet_hours(i.now_local, i.settings.quiet_start_hour, i.settings.quiet_end_hour) {
        return Decision::CenterOnly;
    }
    // 5. «не беспокоить» — события копятся в центре, тостов нет (§4 трея)
    if i.settings.dnd_active(i.now_ms) {
        return Decision::CenterOnly;
    }
    // 6. cooldown по ключу
    if let Some(at) = i.toasted_at {
        let win = cooldown_window(i.synthetic, i.key);
        if !win.is_zero() && i.now_ms.saturating_sub(at) < win.as_millis() as u64 {
            return Decision::CenterOnly;
        }
    }
    // 7. бюджет
    if i.budget.count >= 5 {
        return Decision::CenterOnly;
    }
    Decision::Toast { sound: i.settings.sound }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn factory() -> ToastSettings {
        ToastSettings { enabled: true, err: true, guard: true, warn: false, biz: false, quiet_hours: true, sound: false, ..Default::default() }
    }
    fn noon() -> NaiveTime {
        NaiveTime::from_hms_opt(12, 0, 0).unwrap()
    }
    fn budget() -> BudgetState {
        BudgetState { minute: 0, count: 0 }
    }

    fn base<'a>(settings: &'a ToastSettings, b: &'a BudgetState) -> PolicyInput<'a> {
        PolicyInput { source: Source::Event, kind: Kind::Err, level: Level::Err, key: "pc:link", synthetic: true, seen: false, phase: Phase::Live, settings, now_local: noon(), toasted_at: None, now_ms: 1_000_000, budget: b }
    }

    #[test]
    fn dnd_holds_toast_in_center() {
        let mut s = factory();
        s.dnd = crate::store::settings::DndMode::H1;
        s.dnd_until_ms = 2_000_000;
        let b = budget();
        assert_eq!(decide(base(&s, &b)), Decision::CenterOnly);
    }

    #[test]
    fn dnd_expired_lets_toast_through() {
        let mut s = factory();
        s.dnd = crate::store::settings::DndMode::H1;
        s.dnd_until_ms = 900_000; // срок вышел раньше now_ms
        let b = budget();
        assert_eq!(decide(base(&s, &b)), Decision::Toast { sound: false });
    }

    #[test]
    fn link_down_toasts_on_factory() {
        let s = factory();
        let b = budget();
        assert_eq!(decide(base(&s, &b)), Decision::Toast { sound: false });
    }

    #[test]
    fn seen_ignored() {
        let s = factory();
        let b = budget();
        let mut i = base(&s, &b);
        i.seen = true;
        assert_eq!(decide(i), Decision::Ignore);
    }

    #[test]
    fn agent_event_in_baseline_center_only() {
        let s = factory();
        let b = budget();
        let mut i = base(&s, &b);
        i.synthetic = false;
        i.kind = Kind::Biz;
        i.level = Level::Warn;
        i.phase = Phase::Baseline;
        assert_eq!(decide(i), Decision::CenterOnly);
    }

    #[test]
    fn improvements_never_toast_across_all_toggles() {
        // Улучшение: pc:status sys/ok. Ни при какой из 16 комбинаций переключателей не Toast.
        for mask in 0u8..16 {
            let s = ToastSettings {
                enabled: true,
                err: mask & 1 != 0,
                guard: mask & 2 != 0,
                warn: mask & 4 != 0,
                biz: mask & 8 != 0,
                quiet_hours: false,
                sound: false,
                ..Default::default()
            };
            let b = budget();
            let i = PolicyInput { source: Source::Event, kind: Kind::Sys, level: Level::Ok, key: "pc:status", synthetic: true, seen: false, phase: Phase::Live, settings: &s, now_local: noon(), toasted_at: None, now_ms: 1_000_000, budget: &b };
            assert_ne!(decide(i), Decision::Toast { sound: false }, "mask={mask}");
        }
    }

    #[test]
    fn quiet_hours_boundaries() {
        let s = factory();
        let b = budget();
        let at = |h, m| {
            let mut i = base(&s, &b);
            i.now_local = NaiveTime::from_hms_opt(h, m, 0).unwrap();
            decide(i)
        };
        assert_eq!(at(22, 59), Decision::Toast { sound: false });
        assert_eq!(at(23, 0), Decision::CenterOnly);
        assert_eq!(at(7, 59), Decision::CenterOnly);
        assert_eq!(at(8, 0), Decision::Toast { sound: false });
    }

    #[test]
    fn custom_quiet_hours_wrap_and_same_day() {
        let mut s = factory();
        s.quiet_start_hour = 22;
        s.quiet_end_hour = 7;
        let b = budget();
        let at = |s: &ToastSettings, h, m| {
            let mut i = base(s, &b);
            i.now_local = NaiveTime::from_hms_opt(h, m, 0).unwrap();
            decide(i)
        };
        assert_eq!(at(&s, 21, 59), Decision::Toast { sound: false });
        assert_eq!(at(&s, 22, 0), Decision::CenterOnly);
        assert_eq!(at(&s, 6, 59), Decision::CenterOnly);
        assert_eq!(at(&s, 7, 0), Decision::Toast { sound: false });

        s.quiet_start_hour = 1;
        s.quiet_end_hour = 6;
        assert_eq!(at(&s, 0, 59), Decision::Toast { sound: false });
        assert_eq!(at(&s, 1, 0), Decision::CenterOnly);
        assert_eq!(at(&s, 5, 59), Decision::CenterOnly);
        assert_eq!(at(&s, 6, 0), Decision::Toast { sound: false });
    }

    #[test]
    fn cooldown_windows() {
        assert_eq!(cooldown_window(true, "pc:link"), Duration::ZERO);
        assert_eq!(cooldown_window(true, "pc:actor"), Duration::ZERO);
        assert_eq!(cooldown_window(true, "pc:status"), Duration::from_secs(600));
        assert_eq!(cooldown_window(false, "order:148"), Duration::from_secs(21600));
        // pc:link игнорирует cooldown (повторный обрыв тостится всегда).
        let s = factory();
        let b = budget();
        let mut i = base(&s, &b);
        i.toasted_at = Some(i.now_ms - 1000);
        assert_eq!(decide(i), Decision::Toast { sound: false });
        // pc:status в пределах 10 мин → CenterOnly.
        let mut j = base(&s, &b);
        j.key = "pc:status";
        j.kind = Kind::Guard;
        j.level = Level::Warn;
        j.settings = &s;
        j.toasted_at = Some(j.now_ms - 60_000);
        // guard/warn: warn выключен в factory → CenterOnly по правилу 3 в любом случае; проверим с warn on.
        let s2 = ToastSettings { warn: true, ..factory() };
        j.settings = &s2;
        assert_eq!(decide(j), Decision::CenterOnly);
    }

    #[test]
    fn type_gating() {
        // {err:false, guard:true} + pc:link (err/err): выключен err, но guard? pc:link kind=err не guard → выкл → CenterOnly.
        let s = ToastSettings { err: false, guard: true, ..factory() };
        let b = budget();
        let i = base(&s, &b);
        assert_eq!(decide(i), Decision::CenterOnly, "err off → потеря связи в центр");
        // {err:true, guard:false} + status err (guard/err by level err): level err && err → Toast.
        let s2 = ToastSettings { err: true, guard: false, ..factory() };
        let mut j = base(&s2, &b);
        j.key = "pc:status";
        j.kind = Kind::Guard;
        j.level = Level::Err;
        assert_eq!(decide(j), Decision::Toast { sound: false });
    }

    #[test]
    fn budget_caps_at_five() {
        let s = factory();
        let b = BudgetState { minute: 0, count: 5 };
        assert_eq!(decide(base(&s, &b)), Decision::CenterOnly);
    }
}

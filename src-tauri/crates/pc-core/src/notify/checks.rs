//! Извещения по текущим проверкам и сводка после тихих часов (§3.10).

use std::collections::BTreeMap;

use chrono::{DateTime, FixedOffset, NaiveTime};
use pc_contract::model::{Kind, Level, Status5};
use serde::{Deserialize, Serialize};

use super::policy::{decide, in_quiet_hours, type_enabled, BudgetState, Decision, Phase, PolicyInput, Source};
use crate::ports::ToastRequest;
use crate::store::settings::ToastSettings;
use crate::view::{ModuleView, SectionState, TransportStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Delivery {
    Quiet,
    Sent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckDelivery {
    #[serde(default)]
    states: BTreeMap<String, Delivery>,
    #[serde(default)]
    summary_date: Option<String>,
}

impl CheckDelivery {
    pub(crate) fn clear_inactive(&mut self, settings: &ToastSettings) -> bool {
        let previous = self.states.len();
        self.states.retain(|key, _| key.split_once('/').is_some_and(|(module, check)| {
            if check.is_empty() { settings.quiet_summary && !settings.selected_checks_only }
            else { settings.selected_checks_only && selected(settings, module, check) }
        }));
        previous != self.states.len()
    }
}

struct Problem<'a> {
    key: String,
    module: &'a ModuleView,
    title: &'a str,
    detail: &'a str,
    observed: Option<DateTime<FixedOffset>>,
}

fn selected(settings: &ToastSettings, module: &str, check: &str) -> bool {
    settings.checks.get(&module.to_ascii_lowercase()).and_then(|m| m.get(check)) == Some(&true)
}

fn delivery(
    source: Source, now: &DateTime<FixedOffset>, settings: &ToastSettings, budget: &BudgetState,
) -> Option<bool> {
    match decide(PolicyInput {
        source,
        kind: Kind::Guard,
        level: Level::Warn,
        key: "pc:checks",
        synthetic: true,
        seen: false,
        phase: Phase::Live,
        settings,
        now_local: now.time(),
        toasted_at: None,
        now_ms: now.timestamp_millis().max(0) as u64,
        budget,
    }) {
        Decision::Toast { sound } => Some(sound),
        _ => None,
    }
}

pub(crate) fn collect(
    views: &[ModuleView], settings: &ToastSettings, state: &mut CheckDelivery,
    now: DateTime<FixedOffset>, budget: &mut BudgetState,
) -> Vec<ToastRequest> {
    state.clear_inactive(settings);
    let minute = now.timestamp_millis().max(0) as u64 / 60_000;
    if budget.minute != minute {
        *budget = BudgetState { minute, count: 0 };
    }
    // Ключи сохраняются при потере связи, но не переживают снятие правила или модуля.
    state.states.retain(|key, _| {
        let Some((module, check)) = key.split_once('/') else { return false };
        views.iter().any(|m| m.id.as_str() == module && !m.manifest.planned)
            && (check.is_empty() || selected(settings, module, check))
    });
    let quiet = settings.quiet_hours && in_quiet_hours(now.time(), settings.quiet_start_hour, settings.quiet_end_hour);
    let mut active = Vec::new();
    for m in views.iter().filter(|m| !m.manifest.planned) {
        let Some(s) = &m.status else { continue };
        let observed = m.transport.last_ok.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok());
        if settings.selected_checks_only {
            if s.status == Status5::Idle || !matches!(m.transport.sections.status, Some(SectionState::Ok))
                || !matches!(m.transport.state, TransportStatus::Ok | TransportStatus::Slow)
            {
                continue;
            }
            for p in &s.procs {
                let Some(id) = p.id.as_deref().filter(|id| selected(settings, m.id.as_str(), id)) else { continue };
                if !p.observed_at(now.timestamp_millis()) {
                    continue;
                }
                let key = format!("{}/{id}", m.id);
                match p.level {
                    Status5::Ok => { state.states.remove(&key); }
                    Status5::Degraded | Status5::Err => active.push(Problem {
                        key, module: m, title: &p.name, detail: &p.detail,
                        observed: p.checked_at.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()),
                    }),
                    _ => {}
                }
            }
        } else if settings.quiet_summary {
            let key = format!("{}/", m.id);
            match s.status {
                Status5::Ok | Status5::Idle => { state.states.remove(&key); }
                Status5::Err | Status5::Degraded | Status5::Suspect => {
                    let level = if s.status == Status5::Err { Level::Err } else { Level::Warn };
                    if type_enabled(Kind::Guard, level, settings) {
                        active.push(Problem {
                            key, module: m, title: &s.status_text, detail: &s.status_detail,
                            observed: if m.transport.state == TransportStatus::Down {
                                m.transport.last_status_at.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok())
                            } else { observed },
                        });
                    }
                }
            }
        }
    }
    if !settings.enabled {
        return Vec::new();
    }
    if quiet {
        if settings.quiet_summary {
            for p in &active {
                state.states.entry(p.key.clone()).or_insert(Delivery::Quiet);
            }
        }
        return Vec::new();
    }

    let mut toasts = Vec::new();
    let today = now.format("%Y-%m-%d").to_string();
    let pending: Vec<_> = active.iter().filter(|p| state.states.get(&p.key) == Some(&Delivery::Quiet)).collect();
    let morning = NaiveTime::from_hms_opt(settings.quiet_end_hour.min(23) as u32, 0, 0).unwrap();
    let current = |p: &&Problem<'_>| p.observed.is_some_and(|t| {
        // После сна ждём хотя бы один ответ агента после открытия окна уведомлений.
        let local = t.with_timezone(now.offset());
        local.date_naive() == now.date_naive() && local.time() >= morning && local <= now
    });
    if !pending.is_empty() && pending.iter().all(current) && state.summary_date.as_deref() != Some(&today) {
        if let Some(sound) = delivery(Source::QuietSummary, &now, settings, budget) {
            let mut body = pending.iter().take(3)
                .map(|p| format!("{} · {}", p.module.manifest.name, p.title))
                .collect::<Vec<_>>().join("\n");
            if pending.len() > 3 {
                body.push_str(&format!("\nОсталось ещё: {}", pending.len() - 3));
            }
            toasts.push(ToastRequest {
                toast_id: format!("checks-{today}"), module_id: pending[0].module.id.clone(),
                title: "Проблемы после тихих часов".into(), body, primary: None, sound,
            });
            for p in &pending {
                state.states.insert(p.key.clone(), Delivery::Sent);
            }
            state.summary_date = Some(today.clone());
            budget.count += 1;
        }
    }
    if settings.selected_checks_only {
        for p in active {
            let sent = state.states.get(&p.key);
            let wait_for_summary = sent == Some(&Delivery::Quiet) && settings.quiet_hours && settings.quiet_summary
                && state.summary_date.as_deref() != Some(&today);
            if sent == Some(&Delivery::Sent) || wait_for_summary {
                continue;
            }
            if let Some(sound) = delivery(Source::SelectedCheck, &now, settings, budget) {
                toasts.push(ToastRequest {
                    toast_id: format!("check-{}-{minute}-{}", p.module.id, budget.count), module_id: p.module.id.clone(),
                    title: format!("{} · {}", p.module.manifest.name, p.title), body: p.detail.into(),
                    primary: None, sound,
                });
                state.states.insert(p.key, Delivery::Sent);
                budget.count += 1;
            }
        }
    }
    toasts
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_contract::{normalize, raw::RawStatus};

    fn at(time: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-11-23T{time}+03:00")).unwrap()
    }

    fn module(id: &str, checked: &str, http: &str, level: &str) -> ModuleView {
        let mut m = ModuleView::empty(id.into(), id, "http", "");
        let raw: RawStatus = serde_json::from_value(serde_json::json!({
            "status": level, "status_text": "Результат проверки",
            "procs": [{"id": "certificate", "name": "Сертификат", "detail": "Результат",
                       "level": level, "checked_at": checked, "fresh_for_sec": 600}]
        })).unwrap();
        m.status = Some(normalize::status(&raw).value);
        m.transport.last_ok = Some(at(http).to_rfc3339());
        m.transport.sections.status = Some(SectionState::Ok);
        m
    }

    #[test]
    fn quiet_summary_waits_for_a_real_check_and_excludes_recovered() {
        let mut settings = ToastSettings { selected_checks_only: true, quiet_summary: true, ..Default::default() };
        for id in ["first", "second"] {
            settings.checks.entry(id.into()).or_default().insert("certificate".into(), true);
        }
        let mut state = CheckDelivery::default();
        let mut budget = BudgetState::default();
        let cached = "2026-11-23T07:58:00+03:00";
        let fresh = "2026-11-23T08:02:00+03:00";
        let views = [module("first", cached, "07:59:01", "degraded"), module("second", cached, "07:59:02", "err")];
        assert!(collect(&views, &settings, &mut state, at("07:59:20"), &mut budget).is_empty());
        let views = [module("first", cached, "08:01:00", "degraded"), module("second", cached, "08:01:01", "err")];
        assert!(collect(&views, &settings, &mut state, at("08:01:05"), &mut budget).is_empty());
        let views = [module("first", fresh, "08:02:01", "ok"), module("second", fresh, "08:02:02", "err")];
        settings.dnd_until_ms = at("08:03:00").timestamp_millis() as u64;
        assert!(collect(&views, &settings, &mut state, at("08:02:20"), &mut budget).is_empty());
        // Состояние переживает перезапуск между концом тихих часов и отправкой.
        let encoded = serde_json::to_vec(&state).unwrap();
        state = serde_json::from_slice(&encoded).unwrap();
        let toasts = collect(&views, &settings, &mut state, at("08:03:05"), &mut budget);
        assert_eq!(toasts.len(), 1);
        assert!(toasts[0].body.contains("second"));
        assert!(!toasts[0].body.contains("first"));
        assert!(collect(&views, &settings, &mut state, at("08:03:15"), &mut budget).is_empty());
    }

    #[test]
    fn selection_and_master_switch_are_enforced_and_mode_change_resets_delivery() {
        let mut settings = ToastSettings { selected_checks_only: true, ..Default::default() };
        settings.checks.entry("demo".into()).or_default().insert("certificate".into(), true);
        let mut state = CheckDelivery::default();
        let mut budget = BudgetState::default();
        let checked = "2026-11-23T10:00:00+03:00";
        let views = [module("demo", checked, "10:00:01", "degraded"), module("other", checked, "10:00:01", "err")];
        settings.enabled = false;
        assert!(collect(&views, &settings, &mut state, at("10:00:05"), &mut budget).is_empty());
        settings.enabled = true;
        assert_eq!(collect(&views, &settings, &mut state, at("10:00:15"), &mut budget).len(), 1);
        assert!(collect(&views, &settings, &mut state, at("10:00:25"), &mut budget).is_empty());
        settings.selected_checks_only = false;
        assert!(state.clear_inactive(&settings));
        settings.selected_checks_only = true;
        assert_eq!(collect(&views, &settings, &mut state, at("10:00:35"), &mut budget).len(), 1);
    }
}

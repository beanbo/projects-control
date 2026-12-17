//! ACL: единственное место, где `raw::*` превращается в `model::*` (§3.5). Неизвестные поля игнорируются,
//! поле не того типа — лениентный разбор, иначе дефолт + lint. Никаких правил про конкретные проекты.

use std::collections::HashSet;

use serde_json::Value;

use crate::lint::{is_placeholder, Lint};
use crate::model::*;
use crate::raw::*;
use crate::sanitize::{limits, sanitize_ident, sanitize_text};
use crate::texts;
use crate::time::parse_ts;

#[derive(Debug, Clone, PartialEq)]
pub struct Normalized<T> {
    pub value: T,
    pub lints: Vec<Lint>,
}

struct Ctx {
    lints: Vec<Lint>,
    /// Для секции `vars`/`reveal` образцы значений запрещены всегда.
    no_samples: bool,
}

impl Ctx {
    fn new(no_samples: bool) -> Ctx {
        Ctx { lints: Vec::new(), no_samples }
    }
    fn lint(&mut self, code: &str, field: &str) {
        self.lints.push(Lint::new(code, field));
    }
    fn lint_sample(&mut self, code: &str, field: &str, value: &str) {
        if self.no_samples {
            self.lints.push(Lint::new(code, field));
        } else {
            self.lints.push(Lint::with_sample(code, field, value));
        }
    }
    /// Строка с санитизацией и лимитом; не строка → `None`.
    fn text(&mut self, v: Option<&Value>, field: &str, limit: usize) -> Option<String> {
        let s = match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => return None,
        };
        let out = sanitize_text(&s, limit);
        if out.truncated {
            self.lint("text_truncated", field);
        }
        Some(out.text)
    }
    fn text_or(&mut self, v: Option<&Value>, field: &str, limit: usize) -> String {
        self.text(v, field, limit).unwrap_or_default()
    }
    fn ident(&mut self, v: Option<&Value>, field: &str, limit: usize) -> Option<String> {
        let s = match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => return None,
        };
        let out = sanitize_ident(&s, limit);
        if out.truncated {
            self.lint("text_truncated", field);
        }
        Some(out.text)
    }
    fn bool(&mut self, v: Option<&Value>, field: &str) -> Option<bool> {
        match v {
            Some(Value::Bool(b)) => Some(*b),
            Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                _ => {
                    self.lint("bool_expected", field);
                    None
                }
            },
            Some(Value::Number(n)) => Some(n.as_f64().unwrap_or(0.0) != 0.0),
            None | Some(Value::Null) => None,
            _ => {
                self.lint("bool_expected", field);
                None
            }
        }
    }
    /// Число: число или числовая строка → значение; плейсхолдер → `None` + `number_placeholder`; иначе `None` + `number_expected`.
    fn number(&mut self, v: Option<&Value>, field: &str) -> Option<f64> {
        match v {
            None | Some(Value::Null) => None,
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => {
                let t = s.trim().replace([' ', '\u{a0}'], "");
                if let Ok(n) = t.parse::<f64>() {
                    Some(n)
                } else if is_placeholder(s) {
                    self.lint("number_placeholder", field);
                    None
                } else {
                    self.lint("number_expected", field);
                    None
                }
            }
            Some(_) => {
                self.lint("number_expected", field);
                None
            }
        }
    }
    fn status5(&mut self, v: Option<&Value>, field: &str, on_unknown: Status5, code: &str) -> Option<Status5> {
        match v {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => match Status5::parse(s) {
                Some(st) => Some(st),
                None => {
                    self.lint_sample(code, field, s);
                    Some(on_unknown)
                }
            },
            Some(other) => {
                self.lint_sample(code, field, &other.to_string());
                Some(on_unknown)
            }
        }
    }
}

fn arr(v: Option<&Value>) -> Option<&Vec<Value>> {
    match v {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    }
}

fn obj(v: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    match v {
        Some(Value::Object(o)) => Some(o),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------- Status

pub fn status(raw: &RawStatus) -> Normalized<Status> {
    let mut cx = Ctx::new(false);
    let status = match raw.status.as_ref() {
        Some(Value::String(s)) => match Status5::parse(s) {
            Some(st) => st,
            None => {
                cx.lint_sample("status_unknown", "status", s);
                Status5::Suspect
            }
        },
        other => {
            cx.lint_sample("status_unknown", "status", &other.map(|v| v.to_string()).unwrap_or_default());
            Status5::Suspect
        }
    };
    let unknown_status = cx.lints.iter().any(|l| l.code == "status_unknown");
    let mut status_text = cx.text_or(raw.status_text.as_ref(), "status_text", limits::STATUS_TEXT);
    if status_text.is_empty() {
        cx.lint("status_text_missing", "status_text");
        status_text = texts::default_status_text(status).to_string();
    } else if status_text.split_whitespace().count() > 3 {
        cx.lint("status_text_long", "status_text");
    }
    let mut status_detail = cx.text_or(raw.status_detail.as_ref(), "status_detail", limits::STATUS_DETAIL);
    if unknown_status {
        let raw_s = raw.status.as_ref().map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
        status_detail = format!("агент прислал status={}", sanitize_text(&raw_s.unwrap_or_default(), 32).text);
    }
    if raw.ts.as_ref().and_then(|v| v.as_str()).map(|s| parse_ts(s).is_none()).unwrap_or(raw.ts.is_some()) {
        cx.lint("ts_invalid", "ts");
    }
    let uptime_sec = cx.number(raw.uptime_sec.as_ref(), "uptime_sec").filter(|n| *n >= 0.0).map(|n| n as u64);
    let restarts_24h = cx.number(raw.restarts_24h.as_ref(), "restarts_24h").filter(|n| *n >= 0.0).map(|n| n as u32);
    let last_restart = match obj(raw.last_restart.as_ref()) {
        Some(o) => {
            let ts = o.get("ts").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| parse_ts(s).is_some());
            if ts.is_none() {
                cx.lint("last_restart_no_ts", "last_restart");
            }
            let by = cx.text(o.get("by"), "last_restart.by", limits::REASON);
            let mut reason = cx.text(o.get("reason"), "last_restart.reason", limits::REASON);
            if reason.is_none() {
                reason = cx.text(o.get("text"), "last_restart.text", limits::REASON);
            }
            if ts.is_none() && by.is_none() && reason.is_none() {
                None
            } else {
                Some(LastRestart { ts, by, reason })
            }
        }
        None => {
            if raw.last_restart.as_ref().map(|v| !v.is_null()).unwrap_or(false) {
                cx.lint("last_restart_no_ts", "last_restart");
            }
            None
        }
    };
    let guard = match obj(raw.guard.as_ref()) {
        Some(o) => {
            let mode = cx.text_or(o.get("mode"), "guard.mode", limits::GUARD);
            let text = cx.text_or(o.get("text"), "guard.text", limits::GUARD);
            if is_placeholder(&mode) {
                cx.lint("guard_placeholder", "guard.mode");
                None
            } else {
                Some(Guard { mode, text })
            }
        }
        None => None,
    };
    let restart_hint = cx.text_or(raw.restart_hint.as_ref(), "restart_hint", limits::RESTART_HINT);
    let health_24h = match raw.health_24h.as_ref() {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let (h, fixed) = health_24(s);
            if fixed {
                cx.lint("health_invalid", "health_24h");
            }
            Some(h)
        }
        Some(_) => {
            cx.lint("health_invalid", "health_24h");
            None
        }
    };
    let mut procs = Vec::new();
    let mut check_ids = HashSet::new();
    if let Some(list) = arr(raw.procs.as_ref()) {
        for (i, p) in list.iter().enumerate() {
            let Some(o) = obj(Some(p)) else {
                cx.lint("proc_invalid", &format!("procs[{i}]"));
                continue;
            };
            let name = cx.text_or(o.get("name"), "procs.name", limits::PROC);
            if name.is_empty() {
                cx.lint("proc_invalid", &format!("procs[{i}].name"));
                continue;
            }
            let detail = cx.text_or(o.get("detail"), "procs.detail", limits::PROC);
            let state = cx.text_or(o.get("state"), "procs.state", limits::PROC);
            let level = cx.status5(o.get("level"), "procs.level", Status5::Idle, "proc_level_unknown").unwrap_or(Status5::Idle);
            let id = o.get("id").filter(|v| !v.is_null()).and_then(|v| {
                let valid = v.as_str().filter(|s| crate::manifest::is_valid_id(s)).map(str::to_ascii_lowercase);
                match valid {
                    Some(id) if check_ids.insert(id.clone()) => Some(id),
                    _ => {
                        cx.lint("proc_id_invalid", &format!("procs[{i}].id"));
                        None
                    }
                }
            });
            let checked_at = o.get("checked_at").filter(|v| !v.is_null()).and_then(|v| {
                let stamp = v.as_str().filter(|s| s.len() <= 48 && chrono::DateTime::parse_from_rfc3339(s).is_ok());
                if stamp.is_none() {
                    cx.lint("proc_checked_at_invalid", &format!("procs[{i}].checked_at"));
                }
                stamp.map(str::to_string)
            });
            let fresh_for_sec = o.get("fresh_for_sec").filter(|v| !v.is_null()).and_then(|v| {
                let sec = v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
                if sec.is_none() {
                    cx.lint("proc_fresh_for_invalid", &format!("procs[{i}].fresh_for_sec"));
                }
                sec
            });
            let next_step = cx.text(o.get("next_step"), "procs.next_step", limits::PROC).filter(|s| !s.is_empty());
            procs.push(Proc { name, detail, state, level, id, checked_at, fresh_for_sec, next_step });
        }
    } else if raw.procs.as_ref().map(|v| !v.is_null()).unwrap_or(false) {
        cx.lint("proc_invalid", "procs");
    }
    Normalized {
        value: Status { status, status_text, status_detail, guard, uptime_sec, restarts_24h, last_restart, restart_hint, health_24h, procs },
        lints: cx.lints,
    }
}

/// Полоска здоровья: символы `g o y r .`; короче 24 — дополнить `.` слева, длиннее — последние 24; иные символы → `.`.
/// Возвращает (строка, было ли исправление).
pub fn health_24(s: &str) -> (String, bool) {
    let mut fixed = false;
    let mut chars: Vec<char> = s
        .chars()
        .map(|c| {
            if matches!(c, 'g' | 'o' | 'y' | 'r' | '.') {
                c
            } else {
                fixed = true;
                '.'
            }
        })
        .collect();
    if chars.len() != 24 {
        fixed = true;
    }
    if chars.len() > 24 {
        chars = chars[chars.len() - 24..].to_vec();
    }
    while chars.len() < 24 {
        chars.insert(0, '.');
    }
    (chars.into_iter().collect(), fixed)
}

// ---------------------------------------------------------------------------------------------- Events

/// `poll_ts`/`poll_ms` — время опроса по часам ПК: подстановка для событий без разборного `ts`.
pub fn events(raw: &[RawEvent], poll_ts: &str, poll_ms: i64) -> Normalized<Vec<Event>> {
    let mut cx = Ctx::new(false);
    let mut out = Vec::with_capacity(raw.len());
    for (i, e) in raw.iter().enumerate() {
        let f = |n: &str| format!("events[{i}].{n}");
        let text = cx.text_or(e.text.as_ref(), &f("text"), limits::EVENT_TEXT);
        if text.is_empty() {
            cx.lint("event_text_missing", &f("text"));
            continue;
        }
        let (ts, ts_ms, ts_approx) = match e.ts.as_ref().and_then(|v| v.as_str()).and_then(parse_ts) {
            Some(dt) => (dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), dt.timestamp_millis(), false),
            None => {
                cx.lint("event_ts_invalid", &f("ts"));
                (poll_ts.to_string(), poll_ms, true)
            }
        };
        let level = match e.level.as_ref().and_then(|v| v.as_str()) {
            Some("ok") => Level::Ok,
            Some("warn") => Level::Warn,
            Some("err") => Level::Err,
            other => {
                cx.lint_sample("event_level_unknown", &f("level"), other.unwrap_or(""));
                Level::Warn
            }
        };
        let kind = match e.kind.as_ref().and_then(|v| v.as_str()) {
            Some("guard") => Kind::Guard,
            Some("err") => Kind::Err,
            Some("biz") => Kind::Biz,
            Some("sys") => Kind::Sys,
            other => {
                cx.lint_sample("event_kind_unknown", &f("kind"), other.unwrap_or(""));
                Kind::Sys
            }
        };
        let src = cx.text_or(e.src.as_ref(), &f("src"), limits::EVENT_SRC);
        let dedupe = match cx.ident(e.dedupe.as_ref(), &f("dedupe"), limits::DEDUPE) {
            Some(d) if d.is_empty() => None,
            Some(d) if d.starts_with("pc:") => {
                cx.lint("dedupe_reserved", &f("dedupe"));
                None
            }
            Some(d) => Some(d),
            None => None,
        };
        out.push(Event { ts, ts_ms, level, kind, src, text, dedupe, ts_approx });
    }
    Normalized { value: out, lints: cx.lints }
}

// ---------------------------------------------------------------------------------------------- Vars

pub fn vars(raw: &[RawVar]) -> Normalized<Vec<Var>> {
    let mut cx = Ctx::new(true);
    let mut out = Vec::with_capacity(raw.len());
    for (i, v) in raw.iter().enumerate() {
        let f = |n: &str| format!("vars[{i}].{n}");
        let Some(name) = cx.ident(v.name.as_ref(), &f("name"), limits::VAR_NAME).filter(|n| !n.is_empty()) else {
            cx.lint("var_name_missing", &f("name"));
            continue;
        };
        let secret = cx.bool(v.secret.as_ref(), &f("secret")).unwrap_or(false);
        let value = if secret {
            None
        } else {
            match v.value.as_ref() {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(sanitize_text(s, 0).text),
                Some(other) => Some(other.to_string()),
            }
        };
        let source = cx.text_or(v.source.as_ref(), &f("source"), limits::VAR_META);
        let apply = match v.apply.as_ref().and_then(|x| x.as_str()).and_then(Apply::parse) {
            Some(a) => a,
            None => {
                cx.lint("var_apply_unknown", &f("apply"));
                Apply::Manual
            }
        };
        let apply_unknown = cx.lints.last().map(|l| l.code == "var_apply_unknown" && l.field == f("apply")).unwrap_or(false);
        let hot = cx.bool(v.hot.as_ref(), &f("hot")).unwrap_or(false);
        let vtype = match v.vtype.as_ref().and_then(|x| x.as_str()).map(str::trim) {
            Some(t) if matches!(t, "string" | "int" | "bool" | "url" | "chat_id" | "path") || t.starts_with("enum:") => t.to_string(),
            None => "string".to_string(),
            Some(_) => {
                cx.lint("var_type_unknown", &f("type"));
                "string".to_string()
            }
        };
        let flag = cx.text(v.flag.as_ref(), &f("flag"), limits::VAR_META).filter(|s| !s.is_empty());
        let writable = if apply_unknown {
            false
        } else {
            cx.bool(v.writable.as_ref(), &f("writable")).unwrap_or_else(|| apply.default_writable())
        };
        out.push(Var { name, value, secret, source, apply, hot, vtype, flag, writable });
    }
    Normalized { value: out, lints: cx.lints }
}

pub fn put_result(raw: &RawPutResult) -> Normalized<PutResult> {
    let mut cx = Ctx::new(true);
    let applied = match raw.applied.as_ref().and_then(|v| v.as_str()) {
        Some("live") => Applied::Live,
        Some("restart_required") => Applied::RestartRequired,
        Some("reload_required") => Applied::ReloadRequired,
        _ => {
            cx.lint("applied_unknown", "applied");
            Applied::RestartRequired
        }
    };
    Normalized { value: PutResult { applied }, lints: cx.lints }
}

// ---------------------------------------------------------------------------------------------- Actions

pub fn actions(raw: &[RawAction]) -> Normalized<Vec<Action>> {
    let mut cx = Ctx::new(false);
    let mut out = Vec::with_capacity(raw.len());
    for (i, a) in raw.iter().enumerate() {
        let f = |n: &str| format!("actions[{i}].{n}");
        let label = cx.text_or(a.label.as_ref(), &f("label"), limits::ACTION_LABEL);
        if label.is_empty() {
            cx.lint("action_label_missing", &f("label"));
            continue;
        }
        let mut id = cx.ident(a.id.as_ref(), &f("id"), limits::ACTION_ID).unwrap_or_default();
        if id.is_empty() {
            id = label
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>()
                .trim_matches('_')
                .to_string();
            if id.is_empty() {
                id = format!("action_{i}");
            }
        }
        if !id.is_ascii() {
            cx.lint("action_id_non_ascii", &f("id"));
        }
        let kind = match a.kind.as_ref().and_then(|v| v.as_str()) {
            Some("primary") => ActionKind::Primary,
            Some("default") => ActionKind::Default,
            Some("danger") => ActionKind::Danger,
            other => {
                cx.lint_sample("action_kind_unknown", &f("kind"), other.unwrap_or(""));
                ActionKind::Default
            }
        };
        let mut confirm = obj(a.confirm.as_ref()).map(|o| {
            let body = cx.text_or(o.get("body"), &f("confirm.body"), limits::CONFIRM_BODY);
            let verb = cx.text_or(o.get("verb"), &f("confirm.verb"), limits::CONFIRM_VERB);
            Confirm { body, verb }
        });
        if let Some(c) = confirm.as_mut() {
            if c.verb.is_empty() {
                c.verb = label.clone();
            }
            if c.body.is_empty() {
                c.body = texts::confirm_missing_body(&label);
            }
        }
        if confirm.is_none() && matches!(kind, ActionKind::Primary | ActionKind::Danger) {
            cx.lint("confirm_missing", &f("confirm"));
            confirm = Some(Confirm { body: texts::confirm_missing_body(&label), verb: label.clone() });
        }
        let timeout_sec = cx.number(a.timeout_sec.as_ref(), &f("timeout_sec")).map(|n| n.clamp(1.0, 3600.0) as u32).unwrap_or(90);
        out.push(Action { id, label, kind, confirm, timeout_sec });
    }
    Normalized { value: out, lints: cx.lints }
}

pub fn job_ref(raw: &RawJobRef) -> Option<String> {
    match raw.job.as_ref() {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(sanitize_ident(s, limits::ACTION_ID).text),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

pub fn job(raw: &RawJob) -> Normalized<Job> {
    let mut cx = Ctx::new(false);
    let state = match raw.state.as_ref().and_then(|v| v.as_str()) {
        Some("running") => JobState::Running,
        Some("done") => JobState::Done,
        Some("failed") => JobState::Failed,
        other => {
            cx.lint_sample("job_state_unknown", "state", other.unwrap_or(""));
            JobState::Running
        }
    };
    let output = match raw.output.as_ref() {
        Some(Value::String(s)) => tail_chars(s, limits::JOB_OUTPUT),
        Some(Value::Null) | None => String::new(),
        Some(other) => tail_chars(&other.to_string(), limits::JOB_OUTPUT),
    };
    Normalized { value: Job { state, output }, lints: cx.lints }
}

/// Нормализация списка активных заданий `GET /jobs` (C13).
pub fn active_jobs(raw: &[RawActiveJob]) -> Normalized<Vec<ActiveJob>> {
    let mut cx = Ctx::new(false);
    let mut out = Vec::with_capacity(raw.len());
    for (i, item) in raw.iter().enumerate() {
        let f = |n: &str| format!("jobs[{i}].{n}");
        let Some(job_id) = cx.ident(item.job.as_ref(), &f("job"), limits::ACTION_ID).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(action) = cx.ident(item.action.as_ref(), &f("action"), limits::ACTION_ID).filter(|s| !s.is_empty()) else {
            continue;
        };
        let state = match item.state.as_ref().and_then(|v| v.as_str()) {
            Some("running") | None => JobState::Running,
            Some("done") => JobState::Done,
            Some("failed") => JobState::Failed,
            other => {
                cx.lint_sample("job_state_unknown", &f("state"), other.unwrap_or(""));
                JobState::Running
            }
        };
        let started = item
            .started
            .as_ref()
            .and_then(|v| v.as_str())
            .and_then(parse_ts)
            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        out.push(ActiveJob { job: job_id, action, state, started });
    }
    Normalized { value: out, lints: cx.lints }
}

/// Хвост строки в `limit` символов без управляющих символов (кроме `\n`/`\t`).
pub fn tail_chars(s: &str, limit: usize) -> String {
    let cleaned: String = s.chars().filter(|c| *c == '\n' || *c == '\t' || (*c as u32 >= 0x20 && !(0x7f..0xa0).contains(&(*c as u32)))).collect();
    let n = cleaned.chars().count();
    if n <= limit {
        cleaned
    } else {
        cleaned.chars().skip(n - limit).collect()
    }
}

// ---------------------------------------------------------------------------------------------- Data

pub fn data(raw: &RawData) -> Normalized<Data> {
    let mut cx = Ctx::new(false);
    let mut counters = Vec::new();
    if let Some(list) = arr(raw.counters.as_ref()) {
        for (i, c) in list.iter().enumerate() {
            let Some(o) = obj(Some(c)) else {
                cx.lint("counter_invalid", &format!("counters[{i}]"));
                continue;
            };
            let label = cx.text_or(o.get("label"), "counters.label", limits::COUNTER);
            let value = cx.text_or(o.get("value"), "counters.value", limits::COUNTER);
            let sub = cx.text_or(o.get("sub"), "counters.sub", limits::COUNTER);
            let level = cx.status5(o.get("level"), "counters.level", Status5::Idle, "counter_level_unknown");
            if label.is_empty() && value.is_empty() {
                cx.lint("counter_invalid", &format!("counters[{i}]"));
                continue;
            }
            counters.push(Counter { label, value, sub, level });
        }
    } else if raw.counters.as_ref().map(|v| !v.is_null()).unwrap_or(false) {
        cx.lint("counter_invalid", "counters");
    }
    let table = match obj(raw.table.as_ref()) {
        Some(o) => {
            let title = cx.text_or(o.get("title"), "table.title", limits::CELL);
            let columns: Vec<String> = arr(o.get("columns"))
                .map(|cols| cols.iter().map(|c| cx.text_or(Some(c), "table.columns", limits::COUNTER)).collect())
                .unwrap_or_default();
            let mut widths: Vec<String> = Vec::new();
            if let Some(ws) = arr(o.get("widths")) {
                for w in ws.iter().take(columns.len().max(ws.len()).min(32)) {
                    let s = w.as_str().map(str::trim).unwrap_or("");
                    if is_safe_width(s) {
                        widths.push(s.to_string());
                    } else {
                        cx.lint_sample("table_width_invalid", "table.widths", s);
                        widths.push(String::new());
                    }
                }
            }
            let mut rows: Vec<Vec<Cell>> = Vec::new();
            if let Some(rs) = arr(o.get("rows")) {
                if rs.len() > 50 {
                    cx.lint("table_truncated", "table.rows");
                }
                for r in rs.iter().take(50) {
                    let Some(cells) = arr(Some(r)) else {
                        cx.lint("row_invalid", "table.rows");
                        continue;
                    };
                    rows.push(cells.iter().map(|c| cell(&mut cx, c)).collect());
                }
            }
            Some(DataTable { title, columns, widths, rows })
        }
        None => None,
    };
    Normalized { value: Data { counters, table }, lints: cx.lints }
}

/// Безопасный токен ширины колонки таблицы: `auto` или число с единицей `px|%|fr|ch|rem` (до 16 символов).
fn is_safe_width(s: &str) -> bool {
    if s.is_empty() || s.len() > 16 {
        return false;
    }
    if s == "auto" {
        return true;
    }
    let unit = ["px", "%", "fr", "ch", "rem"].iter().find(|u| s.ends_with(*u));
    let Some(unit) = unit else { return false };
    let num = &s[..s.len() - unit.len()];
    !num.is_empty()
        && num.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && num.parse::<f32>().map(|v| v.is_finite() && v > 0.0).unwrap_or(false)
}

fn cell(cx: &mut Ctx, v: &Value) -> Cell {
    match v {
        Value::Object(o) => {
            let t = cx.text_or(o.get("t"), "table.cell", limits::CELL);
            let level = cx.status5(o.get("level"), "table.cell.level", Status5::Idle, "cell_level_unknown");
            let mono = cx.bool(o.get("mono"), "table.cell.mono").unwrap_or(false);
            let bar = cx.number(o.get("bar"), "table.cell.bar").map(|n| n.clamp(0.0, 100.0) as u8);
            Cell { t, level, mono, bar }
        }
        other => Cell { t: cx.text_or(Some(other), "table.cell", limits::CELL), level: None, mono: false, bar: None },
    }
}

// ---------------------------------------------------------------------------------------------- Log

pub fn log_tail(raw: &RawLogTail) -> Normalized<LogTail> {
    let mut cx = Ctx::new(false);
    let file = cx.ident(raw.file.as_ref(), "file", limits::VAR_NAME).unwrap_or_default();
    let size = match cx.number(raw.size.as_ref(), "size") {
        Some(n) if n >= 0.0 => n as u64,
        _ => {
            cx.lint("log_meta_invalid", "size");
            0
        }
    };
    let offset = match cx.number(raw.offset.as_ref(), "offset") {
        Some(n) if n >= 0.0 => n as u64,
        _ => {
            cx.lint("log_meta_invalid", "offset");
            0
        }
    };
    let text = match raw.text.as_ref() {
        Some(Value::String(s)) => s.clone(),
        _ => {
            cx.lint("log_text_missing", "text");
            String::new()
        }
    };
    Normalized { value: LogTail { file, size, offset, text }, lints: cx.lints }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(l: &[Lint]) -> Vec<&str> {
        l.iter().map(|x| x.code.as_str()).collect()
    }

    #[test]
    fn status_mock_style() {
        let raw: RawStatus = serde_json::from_str(
            r#"{"ts":"2026-09-05T20:31:38.353Z","status":"ok","status_text":"В сети","status_detail":"d","guard":{"mode":"Нет","text":""},
                "uptime_sec":null,"uptime_text":"2д 19ч","restarts_24h":"—","last_restart":{"text":"02.09 11:24 · сторож"},
                "restart_hint":"h","health_24h":"ggg","procs":[{"name":"p","detail":"d","state":"жив","level":"warn"}]}"#,
        )
        .unwrap();
        let n = status(&raw);
        assert_eq!(n.value.status, Status5::Ok);
        assert_eq!(n.value.guard, None);
        assert_eq!(n.value.restarts_24h, None);
        assert_eq!(n.value.uptime_sec, None);
        assert_eq!(n.value.last_restart.as_ref().unwrap().reason.as_deref(), Some("02.09 11:24 · сторож"));
        assert_eq!(n.value.health_24h.as_deref(), Some("....................." .to_owned() + "ggg").as_deref());
        assert_eq!(n.value.procs[0].level, Status5::Idle);
        let c = codes(&n.lints);
        for want in ["guard_placeholder", "number_placeholder", "last_restart_no_ts", "health_invalid", "proc_level_unknown"] {
            assert!(c.contains(&want), "{c:?} lacks {want}");
        }
        assert!(n.lints.iter().find(|l| l.code == "proc_level_unknown").unwrap().sample.as_deref() == Some("warn"));
    }

    #[test]
    fn status_garbage() {
        let raw: RawStatus = serde_json::from_str(r#"{"status":"weird","status_text":"","procs":"x","health_24h":42}"#).unwrap();
        let n = status(&raw);
        assert_eq!(n.value.status, Status5::Suspect);
        assert_eq!(n.value.status_text, "Подозрение");
        assert_eq!(n.value.status_detail, "агент прислал status=weird");
        assert_eq!(n.value.health_24h, None);
        let c = codes(&n.lints);
        assert!(c.contains(&"status_unknown") && c.contains(&"status_text_missing") && c.contains(&"proc_invalid") && c.contains(&"health_invalid"));
    }

    #[test]
    fn status_text_truncated_on_char_boundary() {
        let raw: RawStatus = serde_json::from_str(&format!(r#"{{"status":"ok","status_text":"{}"}}"#, "ы".repeat(50))).unwrap();
        let n = status(&raw);
        assert_eq!(n.value.status_text.chars().count(), 40);
        assert!(codes(&n.lints).contains(&"text_truncated"));
        let (h, fixed) = health_24("абвгдеёжзийклмнопрстуфхцч");
        assert_eq!(h.chars().count(), 24);
        assert!(fixed);
    }

    #[test]
    fn events_rules() {
        let raw: Vec<RawEvent> = serde_json::from_str(
            r#"[{"ts":"2026-09-05T12:40:12+03:00","level":"ok","kind":"biz","src":"x","text":"a","dedupe":"order:148"},
                {"ts":"вчера","level":"fatal","kind":"?","src":"y","text":"b\nc","dedupe":"pc:link"},
                {"text":""}]"#,
        )
        .unwrap();
        let n = events(&raw, "2026-09-05T13:00:00+03:00", 1_000);
        assert_eq!(n.value.len(), 2);
        assert_eq!(n.value[0].dedupe.as_deref(), Some("order:148"));
        assert!(!n.value[0].ts_approx);
        assert!(n.value[1].ts_approx);
        assert_eq!(n.value[1].ts_ms, 1_000);
        assert_eq!(n.value[1].level, Level::Warn);
        assert_eq!(n.value[1].kind, Kind::Sys);
        assert_eq!(n.value[1].dedupe, None);
        assert_eq!(n.value[1].text, "b · c");
        let c = codes(&n.lints);
        assert!(c.contains(&"dedupe_reserved") && c.contains(&"event_ts_invalid") && c.contains(&"event_level_unknown") && c.contains(&"event_text_missing"));
    }

    #[test]
    fn vars_no_samples_and_secret_value_dropped() {
        let raw: Vec<RawVar> = serde_json::from_str(
            r#"[{"name":"BOT_TOKEN","value":"CANARY-1","secret":true,"apply":"restart","type":"weird"},
                {"name":"X","value":"1","apply":"nope","type":"int","writable":true},
                {"name":"HomeID · token","value":"v","apply":"live","type":"enum:a|b"}]"#,
        )
        .unwrap();
        let n = vars(&raw);
        assert_eq!(n.value[0].value, None);
        assert_eq!(n.value[0].vtype, "string");
        assert_eq!(n.value[1].apply, Apply::Manual);
        assert!(!n.value[1].writable);
        assert_eq!(n.value[2].vtype, "enum:a|b");
        assert!(n.value[2].writable);
        assert!(n.lints.iter().all(|l| l.sample.is_none()));
        assert!(!format!("{:?}", n.lints).contains("CANARY"));
    }

    #[test]
    fn actions_rules() {
        let raw: Vec<RawAction> = serde_json::from_str(
            r#"[{"id":"restart","label":"Перезапустить","kind":"primary","confirm":null,"timeout_sec":90},
                {"id":"остановить","label":"Остановить","kind":"danger","confirm":{"body":"b","verb":"v"},"timeout_sec":99999},
                {"label":"Бэкап сейчас","kind":"weird"},
                {"label":""}]"#,
        )
        .unwrap();
        let n = actions(&raw);
        assert_eq!(n.value.len(), 3);
        assert_eq!(n.value[0].confirm.as_ref().unwrap().verb, "Перезапустить");
        assert_eq!(n.value[1].timeout_sec, 3600);
        assert_eq!(n.value[2].id, "бэкап_сейчас");
        assert_eq!(n.value[2].kind, ActionKind::Default);
        let c = codes(&n.lints);
        assert!(c.contains(&"confirm_missing") && c.contains(&"action_id_non_ascii") && c.contains(&"action_kind_unknown") && c.contains(&"action_label_missing"));
    }

    #[test]
    fn data_rules() {
        let rows: Vec<String> = (0..55).map(|i| format!(r#"["r{i}", {{"t":"x","level":"warn","mono":true,"bar":150}}]"#)).collect();
        let raw: RawData = serde_json::from_str(&format!(
            r#"{{"counters":[{{"label":"A","value":"1","sub":"s","level":"ok"}},"bad"],"table":{{"title":"t","columns":["a","b"],"widths":["120px","10px;color:red"],"rows":[{}]}}}}"#,
            rows.join(",")
        ))
        .unwrap();
        let n = data(&raw);
        assert_eq!(n.value.counters.len(), 1);
        let t = n.value.table.unwrap();
        assert_eq!(t.rows.len(), 50);
        assert_eq!(t.widths, vec!["120px".to_string(), String::new()]);
        assert_eq!(t.rows[0][1].bar, Some(100));
        assert_eq!(t.rows[0][1].level, Some(Status5::Idle));
        let c = codes(&n.lints);
        assert!(c.contains(&"table_truncated") && c.contains(&"counter_invalid") && c.contains(&"cell_level_unknown") && c.contains(&"table_width_invalid"));
        let raw2: RawData = serde_json::from_str(r#"{"counters":[],"table":null}"#).unwrap();
        assert_eq!(data(&raw2).value.table, None);
    }

    #[test]
    fn log_and_job() {
        let raw: RawLogTail = serde_json::from_str(r#"{"file":"bot.log","size":"x","offset":10,"text":"a\nb"}"#).unwrap();
        let n = log_tail(&raw);
        assert_eq!(n.value.size, 0);
        assert!(codes(&n.lints).contains(&"log_meta_invalid"));
        let j: RawJob = serde_json::from_str(r#"{"state":"weird","output":"x"}"#).unwrap();
        assert_eq!(job(&j).value.state, JobState::Running);
        assert_eq!(tail_chars(&"a".repeat(10), 3), "aaa");
        assert_eq!(job_ref(&serde_json::from_str(r#"{"job":"abc"}"#).unwrap()).as_deref(), Some("abc"));
    }

    #[test]
    fn active_jobs_rules() {
        let raw: Vec<RawActiveJob> = serde_json::from_str(
            r#"[
                {"job":"j1","action":"restart","state":"running","started":"2026-12-16T10:00:00+03:00"},
                {"job":"j2","action":"reload","state":"weird"},
                {"job":"","action":"restart"},
                {"job":"j3"}
            ]"#,
        )
        .unwrap();
        let n = active_jobs(&raw);
        assert_eq!(n.value.len(), 2);
        assert_eq!(n.value[0].job, "j1");
        assert_eq!(n.value[0].action, "restart");
        assert_eq!(n.value[0].state, JobState::Running);
        assert!(n.value[0].started.is_some());
        assert_eq!(n.value[1].job, "j2");
        assert_eq!(n.value[1].state, JobState::Running);
        assert!(codes(&n.lints).contains(&"job_state_unknown"));
    }
}

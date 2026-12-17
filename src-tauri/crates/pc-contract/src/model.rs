//! Нормализованные типы контракта (то, что видит ядро и UI). Строки уже прошли `sanitize_text`.

use serde::{Deserialize, Serialize};

macro_rules! ts_export {
    ($(#[$m:meta])* $vis:vis struct $name:ident $body:tt) => {
        $(#[$m])*
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(export))]
        $vis struct $name $body
    };
    ($(#[$m:meta])* $vis:vis enum $name:ident $body:tt) => {
        $(#[$m])*
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(export))]
        $vis enum $name $body
    };
}

ts_export! {
    /// Пять статусов контракта (п. 3), ровно эти.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Status5 { Err, Degraded, Suspect, Ok, Idle }
}

impl Status5 {
    pub fn parse(s: &str) -> Option<Status5> {
        match s.trim() {
            "err" => Some(Status5::Err),
            "degraded" => Some(Status5::Degraded),
            "suspect" => Some(Status5::Suspect),
            "ok" => Some(Status5::Ok),
            "idle" => Some(Status5::Idle),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Status5::Err => "err",
            Status5::Degraded => "degraded",
            Status5::Suspect => "suspect",
            Status5::Ok => "ok",
            Status5::Idle => "idle",
        }
    }
    /// Порядок серьёзности для сортировки (спека §2): err 0 → idle 4.
    pub fn rank(self) -> u8 {
        match self {
            Status5::Err => 0,
            Status5::Degraded => 1,
            Status5::Suspect => 2,
            Status5::Ok => 3,
            Status5::Idle => 4,
        }
    }
}

ts_export! {
    /// Уровень события (п. 4).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Level { Ok, Warn, Err }
}

ts_export! {
    /// Вид события (п. 4).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Kind { Guard, Err, Biz, Sys }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Guard { pub mode: String, pub text: String }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LastRestart { pub ts: Option<String>, pub by: Option<String>, pub reason: Option<String> }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Proc {
        pub name: String,
        pub detail: String,
        pub state: String,
        pub level: Status5,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        pub id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        pub checked_at: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        pub fresh_for_sec: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        pub next_step: Option<String>,
    }
}

impl Proc {
    /// Для извещений нужна проверка с фактическим временем, даже если агент отвечает по HTTP.
    pub fn observed_at(&self, now_ms: i64) -> bool {
        let Some(checked) = self.checked_at.as_deref().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()) else {
            return false;
        };
        let age = now_ms - checked.timestamp_millis();
        age >= 0 && self.fresh_for_sec.is_none_or(|sec| age < i64::from(sec) * 1000)
    }
}

ts_export! {
    /// Status (п. 3). `ts` агента живёт в `transport.last_ok`, а не здесь — иначе секция менялась бы каждый опрос.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Status {
        pub status: Status5,
        pub status_text: String,
        pub status_detail: String,
        pub guard: Option<Guard>,
        #[cfg_attr(feature = "ts-export", ts(type = "number | null"))]
        pub uptime_sec: Option<u64>,
        pub restarts_24h: Option<u32>,
        pub last_restart: Option<LastRestart>,
        pub restart_hint: String,
        pub health_24h: Option<String>,
        pub procs: Vec<Proc>,
    }
}

ts_export! {
    /// Event (п. 4) после ACL. `ts_ms` — unix-мс разобранного `ts` (для порядка и `since`).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Event {
        pub ts: String,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub ts_ms: i64,
        pub level: Level,
        pub kind: Kind,
        pub src: String,
        pub text: String,
        pub dedupe: Option<String>,
        pub ts_approx: bool,
    }
}

ts_export! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Apply { Live, Restart, Reload, Manual, Locked }
}

impl Apply {
    pub fn parse(s: &str) -> Option<Apply> {
        match s.trim() {
            "live" => Some(Apply::Live),
            "restart" => Some(Apply::Restart),
            "reload" => Some(Apply::Reload),
            "manual" => Some(Apply::Manual),
            "locked" => Some(Apply::Locked),
            _ => None,
        }
    }
    pub fn default_writable(self) -> bool {
        matches!(self, Apply::Live | Apply::Restart | Apply::Reload)
    }
}

ts_export! {
    /// Var (п. 6). У секретов `value` всегда `null`.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Var {
        pub name: String,
        pub value: Option<String>,
        pub secret: bool,
        pub source: String,
        pub apply: Apply,
        pub hot: bool,
        #[serde(rename = "type")]
        #[cfg_attr(feature = "ts-export", ts(rename = "type"))]
        pub vtype: String,
        pub flag: Option<String>,
        pub writable: bool,
    }
}

ts_export! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Applied { Live, RestartRequired, ReloadRequired }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PutResult { pub applied: Applied }
}

ts_export! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum ActionKind { Primary, Default, Danger }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Confirm { pub body: String, pub verb: String }
}

ts_export! {
    /// Action (п. 7). `id` — непрозрачная строка; при вызове кодируется percent-encoding.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Action { pub id: String, pub label: String, pub kind: ActionKind, pub confirm: Option<Confirm>, pub timeout_sec: u32 }
}

ts_export! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum JobState { Running, Done, Failed }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Job { pub state: JobState, pub output: String }
}

/// Активное задание из `GET /jobs` (C13) для перезахвата после перезапуска пульта.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveJob {
    pub job: String,
    pub action: String,
    pub state: JobState,
    pub started: Option<String>,
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Counter { pub label: String, pub value: String, pub sub: String, pub level: Option<Status5> }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Cell { pub t: String, pub level: Option<Status5>, pub mono: bool, pub bar: Option<u8> }
}

ts_export! {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DataTable {
        pub title: String,
        pub columns: Vec<String>,
        #[serde(default)]
        pub widths: Vec<String>,
        pub rows: Vec<Vec<Cell>>,
    }
}

ts_export! {
    /// Data (п. 8): счётчики и одна таблица (≤ 50 строк).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Data { pub counters: Vec<Counter>, pub table: Option<DataTable> }
}

ts_export! {
    /// Ответ `/log` HTTP-агента (п. 5).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LogTail {
        pub file: String,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub size: u64,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub offset: u64,
        pub text: String,
    }
}

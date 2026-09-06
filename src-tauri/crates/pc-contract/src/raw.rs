//! «Сырые» ответы агента: всё `Option<Value>`, разбор лениентный. Единственное требование — верхний уровень
//! нужной формы (объект / массив), иначе транспорт отдаёт `Decode`.

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawStatus {
    #[serde(default)]
    pub ts: Option<Value>,
    #[serde(default)]
    pub status: Option<Value>,
    #[serde(default)]
    pub status_text: Option<Value>,
    #[serde(default)]
    pub status_detail: Option<Value>,
    #[serde(default)]
    pub guard: Option<Value>,
    #[serde(default)]
    pub uptime_sec: Option<Value>,
    #[serde(default)]
    pub restarts_24h: Option<Value>,
    #[serde(default)]
    pub last_restart: Option<Value>,
    #[serde(default)]
    pub restart_hint: Option<Value>,
    #[serde(default)]
    pub health_24h: Option<Value>,
    #[serde(default)]
    pub procs: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawEvent {
    #[serde(default)]
    pub ts: Option<Value>,
    #[serde(default)]
    pub level: Option<Value>,
    #[serde(default)]
    pub kind: Option<Value>,
    #[serde(default)]
    pub src: Option<Value>,
    #[serde(default)]
    pub text: Option<Value>,
    #[serde(default)]
    pub dedupe: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawVar {
    #[serde(default)]
    pub name: Option<Value>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub secret: Option<Value>,
    #[serde(default)]
    pub source: Option<Value>,
    #[serde(default)]
    pub apply: Option<Value>,
    #[serde(default)]
    pub hot: Option<Value>,
    #[serde(default, rename = "type")]
    pub vtype: Option<Value>,
    #[serde(default)]
    pub flag: Option<Value>,
    #[serde(default)]
    pub writable: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawPutResult {
    #[serde(default)]
    pub applied: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawAction {
    #[serde(default)]
    pub id: Option<Value>,
    #[serde(default)]
    pub label: Option<Value>,
    #[serde(default)]
    pub kind: Option<Value>,
    #[serde(default)]
    pub confirm: Option<Value>,
    #[serde(default)]
    pub timeout_sec: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawJobRef {
    #[serde(default)]
    pub job: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawJob {
    #[serde(default)]
    pub state: Option<Value>,
    #[serde(default)]
    pub output: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawData {
    #[serde(default)]
    pub counters: Option<Value>,
    #[serde(default)]
    pub table: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawLogTail {
    #[serde(default)]
    pub file: Option<Value>,
    #[serde(default)]
    pub size: Option<Value>,
    #[serde(default)]
    pub offset: Option<Value>,
    #[serde(default)]
    pub text: Option<Value>,
}

/// Файловый транспорт: `state.json` целиком.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawState {
    #[serde(default)]
    pub contract: Option<Value>,
    #[serde(default)]
    pub status: Option<RawStatus>,
    #[serde(default)]
    pub vars: Option<Value>,
    #[serde(default)]
    pub actions: Option<Value>,
    #[serde(default)]
    pub data: Option<RawData>,
    #[serde(default)]
    pub logs: Option<Value>,
}

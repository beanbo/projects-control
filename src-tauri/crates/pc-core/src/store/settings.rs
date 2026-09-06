//! `settings.json` (приложение C, schema 1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::repo::Persisted;

fn default_true() -> bool {
    true
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct ToastSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub err: bool,
    #[serde(default = "default_true")]
    pub guard: bool,
    #[serde(default)]
    pub warn: bool,
    #[serde(default)]
    pub biz: bool,
    #[serde(default = "default_true")]
    pub quiet_hours: bool,
    #[serde(default)]
    pub sound: bool,
}

impl Default for ToastSettings {
    fn default() -> Self {
        ToastSettings { enabled: true, err: true, guard: true, warn: false, biz: false, quiet_hours: true, sound: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PollSettings {
    #[serde(default = "PollSettings::default_status")]
    pub status_sec: u32,
    #[serde(default = "PollSettings::default_log")]
    pub log_sec: u32,
    #[serde(default = "PollSettings::default_data")]
    pub data_sec: u32,
}

impl PollSettings {
    fn default_status() -> u32 {
        30
    }
    fn default_log() -> u32 {
        60
    }
    fn default_data() -> u32 {
        300
    }
}

impl Default for PollSettings {
    fn default() -> Self {
        PollSettings { status_sec: 30, log_sec: 60, data_sec: 300 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct GeneralSettings {
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        GeneralSettings { minimize_to_tray: true }
    }
}

/// `rev` в файле не хранится — живёт в памяти `Repository` и уходит в UI внутри `Settings` (§3.11).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct Settings {
    #[serde(default = "Settings::schema_default")]
    pub schema: u32,
    #[serde(default)]
    pub toasts: ToastSettings,
    #[serde(default)]
    pub poll: PollSettings,
    #[serde(default)]
    pub general: GeneralSettings,
    #[serde(default)]
    pub manifest_paths: Vec<String>,
    #[serde(default)]
    pub features: BTreeMap<String, serde_json::Value>,
    /// Ревизия содержимого (в файл не пишется — `rev == 0` в хранилище пропускается; в UI уходит с `rev > 0`).
    #[serde(default, skip_deserializing, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub rev: u64,
}

impl Settings {
    fn schema_default() -> u32 {
        1
    }
    /// Копия с проставленной ревизией — то, что уходит в UI.
    pub fn with_rev(&self, rev: u64) -> Settings {
        let mut s = self.clone();
        s.rev = rev;
        s
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            schema: 1,
            toasts: ToastSettings::default(),
            poll: PollSettings::default(),
            general: GeneralSettings::default(),
            manifest_paths: Vec::new(),
            features: BTreeMap::new(),
            rev: 0,
        }
    }
}

impl Persisted for Settings {
    const SCHEMA: u32 = 1;
    const FILE: &'static str = "settings.json";
    fn schema(&self) -> u32 {
        self.schema
    }
}

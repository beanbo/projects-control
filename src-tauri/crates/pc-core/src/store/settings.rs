//! `settings.json` (приложение C, schema 1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::repo::Persisted;

fn default_true() -> bool {
    true
}

fn default_quiet_start() -> u8 {
    23
}

fn default_quiet_end() -> u8 {
    8
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// «Не беспокоить» (§4): выбранный пункт подменю трея.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub enum DndMode {
    #[default]
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "1h")]
    H1,
    #[serde(rename = "4h")]
    H4,
    #[serde(rename = "morning")]
    Morning,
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
    #[serde(default)]
    pub selected_checks_only: bool,
    // Ключи модуля и проверки из /status.
    #[serde(default)]
    pub checks: BTreeMap<String, BTreeMap<String, bool>>,
    #[serde(default)]
    pub quiet_summary: bool,
    #[serde(default = "default_true")]
    pub quiet_hours: bool,
    #[serde(default = "default_quiet_start")]
    pub quiet_start_hour: u8,
    #[serde(default = "default_quiet_end")]
    pub quiet_end_hour: u8,
    #[serde(default)]
    pub sound: bool,
    // Режим «не беспокоить» — что отмечено в подменю трея.
    #[serde(default)]
    pub dnd: DndMode,
    // Момент окончания «не беспокоить», epoch ms; `0` — выключено.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub dnd_until_ms: u64,
}

impl ToastSettings {
    /// «Не беспокоить» активно на момент `now_ms` (epoch ms). Истёкший срок сам себя выключает.
    pub fn dnd_active(&self, now_ms: u64) -> bool {
        self.dnd_until_ms > now_ms
    }
}

impl Default for ToastSettings {
    fn default() -> Self {
        ToastSettings {
            enabled: true, err: true, guard: true, warn: false, biz: false,
            selected_checks_only: false, checks: BTreeMap::new(), quiet_summary: false,
            quiet_hours: true, quiet_start_hour: 23, quiet_end_hour: 8, sound: false, dnd: DndMode::Off, dnd_until_ms: 0,
        }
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
    #[serde(default = "default_true")]
    pub unload_webview_in_tray: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        GeneralSettings { minimize_to_tray: true, unload_webview_in_tray: true, auto_check_updates: true }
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

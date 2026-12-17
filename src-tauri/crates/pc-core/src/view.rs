//! Типы, уходящие в UI (§3.6): секции `ModuleView`, `ModulePatch`, поток `CoreMessageBody`, `Snapshot`.
//! `seq` присваивает `ChannelSink` в Tauri-слое — здесь его нет.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use pc_contract::model::{Action, Data, Kind, Level, Status, Var};
use pc_contract::LintCount;
use pc_tail::LogLine;

use crate::ids::ModuleId;
use crate::store::settings::Settings;

macro_rules! view {
    ($(#[$m:meta])* $vis:vis struct $name:ident $body:tt) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(export))]
        $(#[$m])*
        $vis struct $name $body
    };
    ($(#[$m:meta])* $vis:vis enum $name:ident $body:tt) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(export))]
        $(#[$m])*
        $vis enum $name $body
    };
}

/// Секции опроса — то, что актор опрашивает по расписанию (≠ `SectionMask` патча).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "lowercase")]
pub enum PollSection {
    Status,
    Events,
    Data,
    Vars,
    Actions,
    Log,
    Jobs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub enum TransportStatus {
    Ok,
    Slow,
    Down,
    Unsupported,
}

view! {
    pub struct Caps { pub put_var: bool, pub reveal: bool }
}

view! {
    #[serde(tag = "kind", rename_all = "lowercase")]
    pub enum Compat { Same, Newer { major: u32 } }
}

view! {
    #[serde(tag = "state", rename_all = "lowercase")]
    pub enum SectionState {
        Ok,
        Err { kind: String, text: String },
        Unsupported,
    }
}

view! {
    /// Состояние секций опроса (sparse: `None` — не опрашивается на этом шаге).
    #[derive(Default)]
    pub struct TransportSections {
        pub status: Option<SectionState>,
        pub events: Option<SectionState>,
        pub data: Option<SectionState>,
        pub vars: Option<SectionState>,
        pub actions: Option<SectionState>,
        pub log: Option<SectionState>,
        pub jobs: Option<SectionState>,
    }
}

view! {
    pub struct TransportView {
        pub kind: String,
        pub address: String,
        pub state: TransportStatus,
        pub caps: Caps,
        pub sections: TransportSections,
        pub compat: Compat,
        pub latency_ms: Option<u32>,
        pub last_ok: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        pub last_status_at: Option<String>,
        pub last_error: Option<String>,
        pub lints: Vec<LintCount>,
        pub manifest_error: Option<String>,
        pub restarts: u32,
        pub acl_fixable: bool,
    }
}

view! {
    /// Непрочитанность считается по `received_ms > read_ms` (оба — часы ПК).
    pub struct AttnView {
        pub count: u32,
        pub err: bool,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub read_ms: u64,
    }
}

view! {
    pub struct EventView {
        pub ts: String,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub ts_ms: i64,
        pub level: Level,
        pub kind: Kind,
        pub src: String,
        pub text: String,
        pub dedupe: Option<String>,
        pub repeat: u32,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub received_ms: u64,
        pub ts_approx: bool,
    }
}

view! {
    pub struct ManifestView {
        pub name: String,
        #[serde(rename = "type")]
        #[cfg_attr(feature = "ts-export", ts(rename = "type"))]
        pub type_label: String,
        pub logs: Vec<String>,
        pub features: Vec<String>,
        pub features_declared: Vec<String>,
        pub transport_kind: String,
        pub address: String,
        pub lints: Vec<LintCount>,
        /// Модуль объявлен, агента ещё нет: показывается серым, не опрашивается.
        pub planned: bool,
    }
}

view! {
    /// Строка таблицы агентов (SPEC3-5): есть у каждого пути, включая модули без актора.
    pub struct AgentRow {
        pub module_id: ModuleId,
        pub source: String,
        pub duplicate_of: Option<String>,
        pub name: String,
        pub kind: String,
        pub address: String,
        pub resolved: Vec<String>,
        pub state: TransportStatus,
        pub manifest_error: Option<String>,
        pub manifest_lints: Vec<LintCount>,
        pub contract_lints: Vec<LintCount>,
        pub compat: Compat,
        pub needs_token: bool,
        #[serde(default)]
        pub token_set: bool,
        pub acl_fixable: bool,
    }
}

view! {
    pub struct JobView {
        pub action_id: String,
        pub job: String,
        pub state: String,
        pub output: String,
        pub started: String,
    }
}

view! {
    pub struct EditView {
        pub name: String,
        pub applied: String,
        pub preview: String,
        pub linked_job: Option<String>,
    }
}

view! {
    /// Полное состояние модуля (в `Snapshot`).
    pub struct ModuleView {
        pub id: ModuleId,
        pub status: Option<Status>,
        pub events: Vec<EventView>,
        pub vars: Option<Vec<Var>>,
        pub actions: Option<Vec<Action>>,
        pub data: Option<Data>,
        pub jobs: Vec<JobView>,
        pub transport: TransportView,
        pub edits: Vec<EditView>,
        pub attn: AttnView,
        pub manifest: ManifestView,
    }
}

impl ModuleView {
    /// Пустой вид модуля (до первого ответа): статус `None`, транспорт `Ok`.
    pub fn empty(id: ModuleId, name: impl Into<String>, transport_kind: impl Into<String>, address: impl Into<String>) -> ModuleView {
        let name = name.into();
        ModuleView {
            id,
            status: None,
            events: Vec::new(),
            vars: None,
            actions: None,
            data: None,
            jobs: Vec::new(),
            transport: TransportView {
                kind: transport_kind.into(),
                address: address.into(),
                state: TransportStatus::Ok,
                caps: Caps { put_var: false, reveal: false },
                sections: TransportSections::default(),
                compat: Compat::Same,
                latency_ms: None,
                last_ok: None,
                last_status_at: None,
                last_error: None,
                lints: Vec::new(),
                manifest_error: None,
                restarts: 0,
                acl_fixable: false,
            },
            edits: Vec::new(),
            attn: AttnView { count: 0, err: false, read_ms: 0 },
            manifest: ManifestView {
                name,
                type_label: String::new(),
                logs: Vec::new(),
                features: Vec::new(),
                features_declared: Vec::new(),
                transport_kind: String::new(),
                address: String::new(),
                lints: Vec::new(),
                planned: false,
            },
        }
    }
}

view! {
    /// Патч: присутствующая секция изменилась (§3.6). `data` — двойной `Option` (секция может стать `null`).
    pub struct ModulePatch {
        pub id: ModuleId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub status: Option<Status>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub events: Option<Vec<EventView>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub vars: Option<Vec<Var>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub actions: Option<Vec<Action>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub data: Option<Option<Data>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub jobs: Option<Vec<JobView>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub transport: Option<TransportView>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub edits: Option<Vec<EditView>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub attn: Option<AttnView>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub manifest: Option<ManifestView>,
    }
}

impl ModulePatch {
    pub fn new(id: ModuleId) -> ModulePatch {
        ModulePatch {
            id,
            status: None,
            events: None,
            vars: None,
            actions: None,
            data: None,
            jobs: None,
            transport: None,
            edits: None,
            attn: None,
            manifest: None,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.status.is_none()
            && self.events.is_none()
            && self.vars.is_none()
            && self.actions.is_none()
            && self.data.is_none()
            && self.jobs.is_none()
            && self.transport.is_none()
            && self.edits.is_none()
            && self.attn.is_none()
            && self.manifest.is_none()
    }
}

view! {
    pub struct JobRef { pub action_id: String, pub job: String }
}

view! {
    pub struct PutOutcome { pub applied: String }
}

view! {
    pub struct EncodingView { pub encoding: String, pub locked: bool }
}

view! {
    /// Ответ команды `log_tail` — чанк для открытия вкладки и для «ещё 64 КБ ↑».
    pub struct LogTailView {
        pub file: String,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub size: u64,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub start: u64,
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub end: u64,
        pub lines: Vec<LogLine>,
        pub encoding: EncodingView,
        pub note: Option<String>,
    }
}

view! {
    pub enum NoticeLevel { Info, Warn, Error }
}

view! {
    pub struct Notice {
        pub key: String,
        pub args: BTreeMap<String, String>,
        pub level: NoticeLevel,
        pub text: String,
        pub sticky: bool,
    }
}

view! {
    #[serde(tag = "kind")]
    pub enum UiIntent {
        OpenModule { id: ModuleId, tab: String },
        ConfirmAction { id: ModuleId, action_id: String },
        ShowWindow,
    }
}

view! {
    pub struct PendingIntent {
        #[cfg_attr(feature = "ts-export", ts(type = "number"))]
        pub token: u64,
        pub intent: UiIntent,
        pub expires_at: String,
    }
}

view! {
    /// Состояние режима обслуживания (Игровой режим + окно стабилизации).
    #[derive(Default)]
    pub struct MaintenanceView {
        pub active: bool,
        #[serde(default)]
        #[cfg_attr(feature = "ts-export", ts(type = "number | null"))]
        pub until_ms: Option<u64>,
    }
}

view! {
    /// Поток в UI без `seq` (его добавляет `ChannelSink`, ADR-5).
    #[allow(clippy::large_enum_variant)]
    #[serde(tag = "type")]
    pub enum CoreMessageBody {
        Snapshot {
            modules: Vec<ModuleView>,
            agents: Vec<AgentRow>,
            settings: Settings,
            notices: Vec<Notice>,
            hidden: bool,
            pending_intent: Option<PendingIntent>,
            #[serde(default)]
            maintenance: MaintenanceView,
        },
        Batch {
            patches: Vec<ModulePatch>,
        },
        ModuleAdded {
            module: ModuleView,
        },
        ModuleRemoved {
            id: ModuleId,
        },
        AgentsChanged {
            agents: Vec<AgentRow>,
        },
        SettingsChanged {
            settings: Settings,
        },
        FeatureChanged {
            feature: String,
            id: ModuleId,
        },
        LogAppend {
            id: ModuleId,
            file: String,
            #[cfg_attr(feature = "ts-export", ts(type = "number"))]
            size: u64,
            #[cfg_attr(feature = "ts-export", ts(type = "[number, number]"))]
            range: [u64; 2],
            rotated: bool,
            encoding: EncodingView,
            lines: Vec<LogLine>,
        },
        Notice(Notice),
        UiIntent {
            pending: PendingIntent,
        },
        VisibilityChanged {
            hidden: bool,
        },
        MaintenanceChanged {
            maintenance: MaintenanceView,
        },
    }
}

bitflags::bitflags! {
    /// Ровно поля `ModulePatch` (Log едет `LogAppend`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SectionMask: u32 {
        const STATUS    = 1 << 0;
        const EVENTS    = 1 << 1;
        const VARS      = 1 << 2;
        const ACTIONS   = 1 << 3;
        const DATA      = 1 << 4;
        const JOBS      = 1 << 5;
        const TRANSPORT = 1 << 6;
        const EDITS     = 1 << 7;
        const ATTN      = 1 << 8;
        const MANIFEST  = 1 << 9;
    }
}

//! Конфигурация модуля и эффективные интервалы опроса (ADR-8).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pc_contract::manifest::Manifest;
use pc_contract::Lint;
use secrecy::SecretString;

use crate::store::settings::{PollSettings, ToastSettings};

/// Что знает актор о модуле: манифест, путь, lint'ы загрузки, каденции, токен, настройки тостов.
#[derive(Clone)]
pub struct ModuleConfig {
    pub manifest: Arc<Manifest>,
    pub path: PathBuf,
    pub lints: Vec<Lint>,
    pub poll: EffectivePoll,
    pub token: Option<SecretString>,
    /// `transport.auth == "token"`.
    pub auth: bool,
    /// Настройки тостов (глобальные; в актор — для `decide`).
    pub toasts: ToastSettings,
}

impl PartialEq for ModuleConfig {
    fn eq(&self, other: &Self) -> bool {
        // Токен в keyring не сравниваем: реконфигурация по манифесту/каденциям/тостам.
        self.manifest == other.manifest && self.path == other.path && self.poll == other.poll && self.auth == other.auth && self.toasts == other.toasts
    }
}

/// `interval = max(манифест, настройки)` — «не чаще, чем разрешает манифест».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectivePoll {
    pub status: Duration,
    pub events: Duration,
    pub data: Duration,
    pub log: Duration,
}

impl EffectivePoll {
    pub fn compute(m: &Manifest, s: &PollSettings) -> EffectivePoll {
        let max = |manifest: Option<u32>, default: u32, setting: u32| {
            let m = manifest.unwrap_or(default).max(setting);
            Duration::from_secs(m as u64)
        };
        EffectivePoll {
            status: max(m.poll_sec.status, 30, s.status_sec),
            events: max(m.poll_sec.events, 60, s.status_sec),
            data: max(m.poll_sec.data, 300, s.data_sec),
            log: Duration::from_secs(s.log_sec as u64),
        }
    }
}

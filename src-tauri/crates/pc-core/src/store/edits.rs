//! `edits.json` (§3.8, приложение C): метки правок переменных (только метки; секреты не хранятся).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::repo::{Persisted, Repository};
use crate::ids::ModuleId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditMark {
    pub ts: String,
    /// `restart_required` | `reload_required`.
    pub applied: String,
    /// Старое значение (только для не-секретов), для «Отменить» PUT'ом.
    pub prev: Option<String>,
    /// Новое значение или `••••` для секрета.
    pub preview: String,
    /// Привязка к job «Перезапустить и применить».
    pub job: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModuleEdits {
    #[serde(default)]
    pub last_seen_manifest: Option<String>,
    #[serde(default)]
    pub vars: BTreeMap<String, EditMark>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditsState {
    #[serde(default = "EditsState::schema_default")]
    pub schema: u32,
    #[serde(default)]
    pub modules: BTreeMap<String, ModuleEdits>,
}

impl EditsState {
    fn schema_default() -> u32 {
        1
    }
}

impl Default for EditsState {
    fn default() -> Self {
        EditsState { schema: 1, modules: BTreeMap::new() }
    }
}

impl Persisted for EditsState {
    const SCHEMA: u32 = 1;
    const FILE: &'static str = "edits.json";
    fn schema(&self) -> u32 {
        self.schema
    }
}

pub struct EditsStore {
    repo: Repository<EditsState>,
}

impl EditsStore {
    pub fn new(repo: Repository<EditsState>) -> EditsStore {
        EditsStore { repo }
    }

    pub fn marks(&self, id: &ModuleId) -> BTreeMap<String, EditMark> {
        self.repo.with(|s| s.modules.get(id.as_str()).map(|m| m.vars.clone()).unwrap_or_default())
    }

    pub fn set(&self, id: &ModuleId, name: &str, mark: EditMark) {
        self.repo.update(|s| {
            s.modules.entry(id.as_str().to_string()).or_default().vars.insert(name.to_string(), mark);
        });
        let _ = self.repo.flush_now();
    }

    pub fn remove(&self, id: &ModuleId, name: &str) {
        self.repo.update(|s| {
            if let Some(m) = s.modules.get_mut(id.as_str()) {
                m.vars.remove(name);
            }
        });
        let _ = self.repo.flush_now();
    }

    /// Проставить job выбранным меткам `restart_required` (снимок при «Перезапустить и применить»).
    pub fn link_job(&self, id: &ModuleId, names: &[String], job: &str) {
        self.repo.update(|s| {
            if let Some(m) = s.modules.get_mut(id.as_str()) {
                for n in names {
                    if let Some(mk) = m.vars.get_mut(n) {
                        mk.job = Some(job.to_string());
                    }
                }
            }
        });
        let _ = self.repo.flush_now();
    }

    /// Снять метки, привязанные к завершённому job. Возвращает снятые имена.
    pub fn clear_linked(&self, id: &ModuleId, job: &str) -> Vec<String> {
        let mut cleared = Vec::new();
        self.repo.update(|s| {
            if let Some(m) = s.modules.get_mut(id.as_str()) {
                let names: Vec<String> = m.vars.iter().filter(|(_, v)| v.job.as_deref() == Some(job)).map(|(k, _)| k.clone()).collect();
                for n in &names {
                    m.vars.remove(n);
                }
                cleared = names;
            }
        });
        if !cleared.is_empty() {
            let _ = self.repo.flush_now();
        }
        cleared
    }

    /// Очистить привязку job (Failed/Timeout/Lost) без снятия меток.
    pub fn unlink_job(&self, id: &ModuleId, job: &str) {
        self.repo.update(|s| {
            if let Some(m) = s.modules.get_mut(id.as_str()) {
                for v in m.vars.values_mut() {
                    if v.job.as_deref() == Some(job) {
                        v.job = None;
                    }
                }
            }
        });
        let _ = self.repo.flush_now();
    }
}

pub type SharedEdits = Arc<EditsStore>;

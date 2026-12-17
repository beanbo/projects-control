//! `seen-events.json` (§3.10, приложение C). Единственный писатель — актор через `SeenStore`.
//! Шаг 1 использует `last` (каналы) и `read_ms`; `seen`/`toasted` наполняются со шага 3 (policy).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::repo::{Persisted, Repository};
use crate::ids::ModuleId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    Up,
    Down,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastKnown {
    #[serde(default)]
    pub link: Option<Link>,
    #[serde(default)]
    pub link_since: Option<String>,
    #[serde(default)]
    pub status: Option<pc_contract::model::Status5>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleSeen {
    #[serde(default)]
    pub seen: BTreeMap<String, u64>,
    #[serde(default)]
    pub read_ms: u64,
    #[serde(default)]
    pub toasted: BTreeMap<String, u64>,
    #[serde(default)]
    pub last: LastKnown,
    #[serde(default)]
    pub last_seen_manifest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SeenState {
    #[serde(default = "SeenState::schema_default")]
    pub schema: u32,
    #[serde(default)]
    pub modules: BTreeMap<String, ModuleSeen>,
    #[serde(default)]
    pub(crate) check_delivery: crate::notify::checks::CheckDelivery,
    #[serde(default)]
    pub(crate) manifest_ids: BTreeMap<String, String>,
}

impl SeenState {
    fn schema_default() -> u32 {
        1
    }
}

impl Default for SeenState {
    fn default() -> Self {
        SeenState { schema: 1, modules: BTreeMap::new(), check_delivery: Default::default(), manifest_ids: BTreeMap::new() }
    }
}

impl Persisted for SeenState {
    const SCHEMA: u32 = 1;
    const FILE: &'static str = "seen-events.json";
    fn schema(&self) -> u32 {
        self.schema
    }
}

/// Обёртка над `Repository<SeenState>` с доменными операциями.
pub struct SeenStore {
    repo: Repository<SeenState>,
}

impl SeenStore {
    pub fn new(repo: Repository<SeenState>) -> SeenStore {
        SeenStore { repo }
    }

    pub fn last(&self, id: &ModuleId) -> LastKnown {
        self.repo.with(|s| s.modules.get(id.as_str()).map(|m| m.last.clone()).unwrap_or_default())
    }

    pub fn read_ms(&self, id: &ModuleId) -> u64 {
        self.repo.with(|s| s.modules.get(id.as_str()).map(|m| m.read_ms).unwrap_or(0))
    }

    /// Снимок seen-ключей и toasted для актора (загрузка при создании).
    pub fn seen_state(&self, id: &ModuleId) -> (BTreeMap<String, u64>, BTreeMap<String, u64>) {
        self.repo.with(|s| s.modules.get(id.as_str()).map(|m| (m.seen.clone(), m.toasted.clone())).unwrap_or_default())
    }

    /// Записать seen-ключ (время приёма) и, при показе тоста, отметку toasted; GC при росте. Запись — debounce.
    pub fn record(&self, id: &ModuleId, seen_key: &str, received_ms: u64, toasted: Option<(&str, u64)>) {
        self.repo.update(|s| {
            let m = s.modules.entry(id.as_str().to_string()).or_default();
            m.seen.insert(seen_key.to_string(), received_ms);
            if let Some((key, at)) = toasted {
                m.toasted.insert(key.to_string(), at);
            }
            gc_module(m, now_ms());
        });
        let _ = self.repo.flush_debounced();
    }

    /// Дописать отложенные изменения по истечении окна debounce.
    pub fn flush_debounced(&self) {
        let _ = self.repo.flush_debounced();
    }

    /// Обновить `last_seen_manifest` у активных модулей и удалить из `seen-events.json`
    /// модули, которых нет в манифестах дольше 7 дней (или пустые легаси-записи).
    pub fn prune_removed(&self, active_ids: &std::collections::HashSet<String>, now: u64) -> bool {
        let now_iso = pc_contract::time::now_rfc3339();
        let mut changed = false;
        self.repo.update(|s| {
            let keys: Vec<String> = s.modules.keys().cloned().collect();
            for key in keys {
                if active_ids.contains(&key) {
                    if let Some(m) = s.modules.get_mut(&key) {
                        // Не переписываем файл каждую минуту: достаточно обновлять метку раз в день.
                        let stale_stamp = m
                            .last_seen_manifest
                            .as_deref()
                            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                            .map(|dt| now.saturating_sub(dt.timestamp_millis().max(0) as u64) > DAY_MS)
                            .unwrap_or(true);
                        if stale_stamp {
                            m.last_seen_manifest = Some(now_iso.clone());
                            changed = true;
                        }
                    }
                    continue;
                }
                let remove = match s.modules.get_mut(&key) {
                    None => false,
                    Some(m) => {
                        if m.seen.is_empty() && m.toasted.is_empty() {
                            true
                        } else if let Some(ts) = m.last_seen_manifest.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) {
                            now.saturating_sub(ts.timestamp_millis().max(0) as u64) > REMOVED_MODULE_TTL_MS
                        } else {
                            let newest = m.seen.values().chain(m.toasted.values()).copied().max().unwrap_or(0);
                            if newest == 0 || now.saturating_sub(newest) > REMOVED_MODULE_TTL_MS {
                                true
                            } else {
                                m.last_seen_manifest = Some(now_iso.clone());
                                changed = true;
                                false
                            }
                        }
                    }
                };
                if remove {
                    s.modules.remove(&key);
                    changed = true;
                }
            }
        });
        if changed {
            let _ = self.repo.flush_debounced();
        }
        changed
    }

    /// Обновить `last` модуля и записать немедленно (редкое событие).
    pub fn set_last(&self, id: &ModuleId, last: LastKnown) {
        self.repo.update(|s| {
            s.modules.entry(id.as_str().to_string()).or_default().last = last;
        });
        let _ = self.repo.flush_now();
    }

    /// Отметить события прочитанными (одна запись файла, §3.10).
    pub fn mark_read(&self, ids: &[ModuleId], now_ms: u64) {
        self.repo.update(|s| {
            for id in ids {
                s.modules.entry(id.as_str().to_string()).or_default().read_ms = now_ms;
            }
        });
        let _ = self.repo.flush_now();
    }

    pub fn repo(&self) -> &Repository<SeenState> {
        &self.repo
    }

    /// Финальная запись (при остановке/завершении сеанса).
    pub fn flush(&self) {
        let _ = self.repo.flush();
    }
}

pub type SharedSeen = Arc<SeenStore>;

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const REMOVED_MODULE_TTL_MS: u64 = 7 * DAY_MS;
const MONTH_MS: u64 = 30 * DAY_MS;
/// Предел на ключи агента (§3.10).
const AGENT_MAX: usize = 1000;
/// Отдельный предел на синтетические ключи ядра (`pc:*`).
const SYNTH_MAX: usize = 200;

/// Синтетический ли ключ: `seen_key` — это `ts|key`, у ядра `key` начинается с `pc:`.
fn is_synthetic(seen_key: &str) -> bool {
    seen_key.split_once('|').is_some_and(|(_, key)| key.starts_with("pc:"))
}

/// GC ветки: seen старше 30 дней, ключи агента ≤ 1000, ключи ядра ≤ 200, toasted ≤ 100 (§3.10).
///
/// Две корзины, а не одна: общий предел означал, что «мигающий» модуль за сутки вытесняет
/// из дедупа всю настоящую историю агента. Замер 12.09.2026: у самого разговорчивого модуля
/// в файле лежал ровно предел ключей, а самый старый из них был двухсуточной давности —
/// остальное съели смены статуса и прочие служебные записи. Событие старше этой глубины
/// пульт считает новым и может показать тостом повторно.
fn gc_module(m: &mut ModuleSeen, now: u64) {
    type SeenEntry = (String, u64);
    if m.seen.len() > AGENT_MAX || m.seen.values().any(|&r| now.saturating_sub(r) > MONTH_MS) {
        let (mut synth, mut agent): (Vec<SeenEntry>, Vec<SeenEntry>) = m
            .seen
            .iter()
            .filter(|(_, &r)| now.saturating_sub(r) <= MONTH_MS)
            .map(|(k, v)| (k.clone(), *v))
            .partition(|(k, _)| is_synthetic(k));
        for (bucket, cap) in [(&mut agent, AGENT_MAX), (&mut synth, SYNTH_MAX)] {
            bucket.sort_by_key(|a| std::cmp::Reverse(a.1));
            bucket.truncate(cap);
        }
        m.seen = agent.into_iter().chain(synth).collect();
    }
    if m.toasted.len() > 100 {
        let mut kept: Vec<SeenEntry> = m.toasted.iter().map(|(k, v)| (k.clone(), *v)).collect();
        kept.sort_by_key(|a| std::cmp::Reverse(a.1));
        kept.truncate(100);
        m.toasted = kept.into_iter().collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gc_keeps_newest_1000() {
        let mut m = ModuleSeen::default();
        for i in 0..1500u64 {
            m.seen.insert(format!("k{i}"), 1_000_000 + i);
        }
        gc_module(&mut m, 2_000_000);
        assert_eq!(m.seen.len(), 1000);
        assert!(m.seen.contains_key("k1499"));
        assert!(!m.seen.contains_key("k0"));
    }

    #[test]
    fn gc_keeps_agent_history_when_core_events_flood() {
        // 900 настоящих событий агента и 5000 смен статуса: история агента должна уцелеть.
        let mut m = ModuleSeen::default();
        for i in 0..900u64 {
            m.seen.insert(format!("2026-09-01T00:00:00Z|#{i}"), 1_000_000 + i);
        }
        for i in 0..5000u64 {
            m.seen.insert(format!("2026-09-10T00:00:{i:02}Z|pc:status"), 2_000_000 + i);
        }
        gc_module(&mut m, 2_100_000);
        let agent = m.seen.keys().filter(|k| !is_synthetic(k)).count();
        let synth = m.seen.keys().filter(|k| is_synthetic(k)).count();
        assert_eq!(agent, 900, "ключи агента вытеснять нельзя");
        assert_eq!(synth, SYNTH_MAX);
    }

    #[test]
    fn gc_drops_older_than_30d() {
        let mut m = ModuleSeen::default();
        let now = 100 * 24 * 60 * 60 * 1000u64;
        m.seen.insert("old".into(), 0);
        m.seen.insert("fresh".into(), now - 1000);
        // добавить ещё, чтобы превысить порог и запустить GC
        for i in 0..1001u64 {
            m.seen.insert(format!("x{i}"), now - 2000);
        }
        gc_module(&mut m, now);
        assert!(!m.seen.contains_key("old"));
    }

    #[test]
    fn prune_removed_drops_empty_and_expired_modules() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(crate::store::StoreThread::spawn());
        let (repo, _) = Repository::<SeenState>::load(dir.path(), crate::store::RepoConfig { debounce: None, corrupt_notice: "x" }, store);
        let seen = SeenStore::new(repo);
        let now = 100 * DAY_MS;
        seen.repo().update(|s| {
            s.modules.insert("active".into(), ModuleSeen::default());
            s.modules.insert("empty_old".into(), ModuleSeen::default());
            let mut expired = ModuleSeen::default();
            expired.seen.insert("k".into(), now - 10 * DAY_MS);
            s.modules.insert("expired".into(), expired);
            let mut fresh = ModuleSeen::default();
            fresh.seen.insert("k".into(), now - DAY_MS);
            s.modules.insert("recently_detached".into(), fresh);
        });
        let active: std::collections::HashSet<String> = ["active".to_string()].into_iter().collect();
        assert!(seen.prune_removed(&active, now));
        seen.repo().with(|s| {
            assert!(s.modules.contains_key("active"));
            assert!(!s.modules.contains_key("empty_old"));
            assert!(!s.modules.contains_key("expired"));
            assert!(s.modules.contains_key("recently_detached"));
            assert!(s.modules["recently_detached"].last_seen_manifest.is_some());
        });
    }
}

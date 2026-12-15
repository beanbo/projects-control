//! `Repository<T>`: атомарная запись temp→rename на потоке `store`, версия схемы, без миграций (§3.11).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde::de::DeserializeOwned;
use serde::Serialize;

use super::thread::StoreThread;
use std::sync::Arc;

pub trait Persisted: Serialize + DeserializeOwned + Default + Send + 'static {
    const SCHEMA: u32;
    const FILE: &'static str;
    fn schema(&self) -> u32;
}

pub struct RepoConfig {
    pub debounce: Option<Duration>,
    pub corrupt_notice: &'static str,
}

/// Уведомление о проблеме загрузки/записи (в UI как баннер).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoNotice {
    pub key: &'static str,
    pub text: String,
}

pub struct Repository<T: Persisted> {
    path: PathBuf,
    state: Mutex<T>,
    cfg: RepoConfig,
    stamp: Mutex<Option<(SystemTime, u64)>>,
    last_flush: Mutex<Option<Instant>>,
    rev: AtomicU64,
    dirty: std::sync::atomic::AtomicBool,
    store: Arc<StoreThread>,
}

impl<T: Persisted> Repository<T> {
    /// Загрузить из `dir/T::FILE`. Возвращает репозиторий и, при проблеме, уведомление.
    pub fn load(dir: &Path, cfg: RepoConfig, store: Arc<StoreThread>) -> (Repository<T>, Option<RepoNotice>) {
        let path = dir.join(T::FILE);
        let (value, notice, stamp) = read_file::<T>(&path, &cfg);
        (
            Repository {
                path,
                state: Mutex::new(value),
                cfg,
                stamp: Mutex::new(stamp),
                last_flush: Mutex::new(None),
                rev: AtomicU64::new(1),
                dirty: std::sync::atomic::AtomicBool::new(false),
                store,
            },
            notice,
        )
    }

    pub fn read(&self) -> T
    where
        T: Clone,
    {
        self.state.lock().unwrap().clone()
    }

    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.state.lock().unwrap())
    }

    pub fn rev(&self) -> u64 {
        self.rev.load(Ordering::SeqCst)
    }

    /// Изменить значение, пометить dirty, вернуть новую ревизию. Запись — через `flush`/`flush_now`.
    pub fn update(&self, f: impl FnOnce(&mut T)) -> u64 {
        {
            let mut g = self.state.lock().unwrap();
            f(&mut g);
        }
        self.dirty.store(true, Ordering::SeqCst);
        self.rev.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Записать с учётом `cfg.debounce`: при частых обновлениях оставляет dirty до следующего тика.
    pub fn flush_debounced(&self) -> std::io::Result<()> {
        if !self.dirty.load(Ordering::SeqCst) {
            return Ok(());
        }
        if let Some(debounce) = self.cfg.debounce {
            if let Some(last) = *self.last_flush.lock().unwrap() {
                if last.elapsed() < debounce {
                    return Ok(());
                }
            }
        }
        self.flush()
    }

    /// Записать, если dirty. Блокирует до конца записи на потоке `store`.
    pub fn flush(&self) -> std::io::Result<()> {
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        self.flush_now()
    }

    /// Записать безусловно (read_ms, last).
    pub fn flush_now(&self) -> std::io::Result<()> {
        self.dirty.store(false, Ordering::SeqCst);
        let bytes = {
            let g = self.state.lock().unwrap();
            serde_json::to_vec_pretty(&*g).map_err(std::io::Error::other)?
        };
        let path = self.path.clone();
        let stamp = self.store.run(move || write_atomic(&path, &bytes))?;
        *self.stamp.lock().unwrap() = Some(stamp);
        *self.last_flush.lock().unwrap() = Some(Instant::now());
        Ok(())
    }

    /// Сначала сохранить изменение, затем опубликовать его в памяти. Вызывается
    /// из единственного обработчика настроек, который сериализует изменения.
    pub fn replace(&self, value: T) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&value).map_err(std::io::Error::other)?;
        let path = self.path.clone();
        let stamp = self.store.run(move || write_atomic(&path, &bytes))?;
        *self.state.lock().unwrap() = value;
        *self.stamp.lock().unwrap() = Some(stamp);
        self.dirty.store(false, Ordering::SeqCst);
        self.rev.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    /// Внешняя правка: `(mtime,len)` изменился → перечитать, `rev + 1`. Возвращает `true`, если перечитали.
    pub fn reload_if_changed(&self) -> std::io::Result<bool> {
        let cur = std::fs::metadata(&self.path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        let same = { *self.stamp.lock().unwrap() == cur };
        if same {
            return Ok(false);
        }
        let (value, _notice, stamp) = read_file::<T>(&self.path, &self.cfg);
        *self.state.lock().unwrap() = value;
        *self.stamp.lock().unwrap() = stamp;
        self.rev.fetch_add(1, Ordering::SeqCst);
        Ok(true)
    }

    pub fn debounce(&self) -> Option<Duration> {
        self.cfg.debounce
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn read_file<T: Persisted>(path: &Path, cfg: &RepoConfig) -> (T, Option<RepoNotice>, Option<(SystemTime, u64)>) {
    let meta = std::fs::metadata(path).ok();
    let stamp = meta.as_ref().and_then(|m| Some((m.modified().ok()?, m.len())));
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (T::default(), None, None),
        Err(_) => return (T::default(), None, stamp),
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) => {
            let schema = v.get("schema").and_then(|s| s.as_u64()).unwrap_or(0) as u32;
            if schema != T::SCHEMA {
                backup(path, &format!("schema{schema}"));
                return (T::default(), Some(RepoNotice { key: "schema_mismatch", text: "файл создан другой версией приложения, состояние сброшено".into() }), stamp);
            }
            match serde_json::from_value::<T>(v) {
                Ok(val) => (val, None, stamp),
                Err(_) => {
                    backup(path, "corrupt");
                    (T::default(), Some(RepoNotice { key: "corrupt", text: cfg.corrupt_notice.into() }), stamp)
                }
            }
        }
        Err(_) => {
            backup(path, "corrupt");
            (T::default(), Some(RepoNotice { key: "corrupt", text: cfg.corrupt_notice.into() }), stamp)
        }
    }
}

fn backup(path: &Path, tag: &str) {
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("state");
    let backup = path.with_file_name(format!("{name}.{tag}-{ts}.json"));
    let _ = std::fs::rename(path, backup);
}

/// Удалить осиротевшие временные файлы `.tmp*` старше 10 минут (остаются после аварийного выхода).
pub fn cleanup_stale_temps(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if !name.starts_with(".tmp") || !path.is_file() {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .map(|age| age > Duration::from_secs(600))
            .unwrap_or(false);
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// temp → sync_all → rename (на Windows — `MoveFileExW(REPLACE_EXISTING)`). Возвращает штамп нового файла.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<(SystemTime, u64)> {
    use std::io::Write;
    let dir = path.parent().ok_or_else(|| std::io::Error::other("нет каталога"))?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    let file = tmp.persist(path).map_err(|e| e.error)?;
    file.sync_all().ok();
    let meta = std::fs::metadata(path)?;
    Ok((meta.modified()?, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::settings::Settings;

    fn store() -> Arc<StoreThread> {
        Arc::new(StoreThread::spawn())
    }

    #[test]
    fn load_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, notice) = Repository::<Settings>::load(dir.path(), RepoConfig { debounce: None, corrupt_notice: "x" }, store());
        assert!(notice.is_none());
        assert_eq!(repo.read().poll.status_sec, 30);
        assert_eq!(repo.rev(), 1);
    }

    #[test]
    fn update_flush_reload_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = Repository::<Settings>::load(dir.path(), RepoConfig { debounce: None, corrupt_notice: "x" }, store());
        let rev = repo.update(|s| s.manifest_paths.push("C:/a".into()));
        assert_eq!(rev, 2);
        repo.flush_now().unwrap();
        let text = std::fs::read_to_string(repo.path()).unwrap();
        assert!(text.contains("C:/a"));
        assert!(!text.contains("\"rev\""), "rev не пишется в файл");
        // Внешняя правка.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(repo.path(), r#"{"schema":1,"manifest_paths":["C:/b"]}"#).unwrap();
        assert!(repo.reload_if_changed().unwrap());
        assert_eq!(repo.read().manifest_paths, vec!["C:/b".to_string()]);
    }

    #[test]
    fn corrupt_and_schema_mismatch_backup() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
        let (repo, notice) = Repository::<Settings>::load(dir.path(), RepoConfig { debounce: None, corrupt_notice: "повреждён" }, store());
        assert_eq!(notice.unwrap().key, "corrupt");
        assert_eq!(repo.read().poll.status_sec, 30);
        assert!(std::fs::read_dir(dir.path()).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().contains(".corrupt-")));

        let dir2 = tempfile::tempdir().unwrap();
        std::fs::write(dir2.path().join("settings.json"), r#"{"schema":99}"#).unwrap();
        let (_repo2, notice2) = Repository::<Settings>::load(dir2.path(), RepoConfig { debounce: None, corrupt_notice: "x" }, store());
        assert_eq!(notice2.unwrap().key, "schema_mismatch");
        assert!(std::fs::read_dir(dir2.path()).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().contains(".schema99-")));
    }

    #[test]
    fn debounce_defers_rapid_flushes_until_elapsed() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = Repository::<Settings>::load(dir.path(), RepoConfig { debounce: Some(Duration::from_millis(80)), corrupt_notice: "x" }, store());
        repo.update(|s| s.manifest_paths.push("C:/first".into()));
        repo.flush_debounced().unwrap();
        assert!(std::fs::read_to_string(repo.path()).unwrap().contains("C:/first"));
        repo.update(|s| s.manifest_paths.push("C:/second".into()));
        repo.flush_debounced().unwrap();
        assert!(!std::fs::read_to_string(repo.path()).unwrap().contains("C:/second"), "ранний flush должен откладываться");
        std::thread::sleep(Duration::from_millis(95));
        repo.flush_debounced().unwrap();
        assert!(std::fs::read_to_string(repo.path()).unwrap().contains("C:/second"));
    }
}

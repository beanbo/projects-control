//! Приёмка подключения и отключения модулей через настройки (§3.2, §3.11).

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pc_contract::model::{Status, Status5};
use pc_core::ports::{NullOs, OsPort, SinkHolder, TrayView};
use pc_core::view::AgentRow;
use pc_core::{CoreMessageBody, ModuleId, PcCore, Settings, Sink};
use serde_json::json;

const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Messages(Mutex<Vec<CoreMessageBody>>);

impl Sink for Messages {
    fn send(&self, body: CoreMessageBody) {
        self.0.lock().unwrap().push(body);
    }
}

fn start(dir: &Path) -> PcCore {
    pc_core::start(
        dir.to_path_buf(),
        Arc::new(NullOs),
        SinkHolder::new(),
        vec![],
    )
}

fn shutdown(core: &PcCore) {
    core.block_on(async { tokio::time::timeout(DEADLINE, core.handle.shutdown()).await })
        .expect("ядро не остановилось");
}

fn subscribe(core: &PcCore) -> (Arc<Messages>, Settings, Vec<AgentRow>) {
    let messages = Arc::new(Messages::default());
    core.block_on(async {
        tokio::time::timeout(DEADLINE, core.handle.subscribe(messages.clone())).await
    })
    .expect("ядро не приняло подписку");
    let (settings, agents) = messages
        .0
        .lock()
        .unwrap()
        .iter()
        .find_map(|message| match message {
            CoreMessageBody::Snapshot {
                settings, agents, ..
            } => Some((settings.clone(), agents.clone())),
            _ => None,
        })
        .expect("ядро не отправило начальный снимок");
    (messages, settings, agents)
}

fn write_manifest(path: &Path, id: &str) {
    fs::write(path, json!({"id":id,"name":id,"planned":true}).to_string()).unwrap();
}

fn write_settings(dir: &Path, paths: &[&Path]) {
    fs::write(
        dir.join("settings.json"),
        json!({"schema":1,"manifest_paths":paths}).to_string(),
    )
    .unwrap();
}

fn update_paths(core: &PcCore, paths: Vec<String>, rev: u64) -> pc_core::err::CmdResult<Settings> {
    core.block_on(async {
        tokio::time::timeout(
            DEADLINE,
            core.handle
                .settings_update(json!({"manifest_paths":paths}), rev),
        )
        .await
    })
    .expect("ядро не ответило на изменение списка путей")
}

fn assert_modules(core: &PcCore, expected: &[&str]) {
    let mut actual: Vec<_> = core
        .store
        .snapshot()
        .into_iter()
        .map(|m| m.id.to_string())
        .collect();
    actual.sort();
    assert_eq!(actual, expected);
}

#[test]
fn detach_removes_directory_source_and_known_unreadable_duplicate_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let primary = dir.path().join("primary");
    let duplicate = dir.path().join("duplicate.json");
    let unavailable = dir.path().join("duplicate.hidden");
    let neighbor = dir.path().join("neighbor.json");
    fs::create_dir(&primary).unwrap();
    write_manifest(&primary.join("pc-module.json"), "watch_node");
    write_manifest(&duplicate, "WATCH_NODE");
    write_manifest(&neighbor, "neighbor");
    write_settings(dir.path(), &[&primary, &duplicate, &neighbor]);

    {
        let core = start(dir.path());
        let (_, _, rows) = subscribe(&core);
        assert_modules(&core, &["neighbor", "watch_node"]);
        assert!(rows
            .iter()
            .any(|row| row.duplicate_of.as_deref() == Some("watch_node")
                && row.source == duplicate.to_string_lossy()));
        shutdown(&core);
    }

    // Нечитаемый сейчас дубль уже был виден в предыдущем сеансе ядра.
    fs::rename(&duplicate, &unavailable).unwrap();
    {
        let core = start(dir.path());
        let (messages, settings, rows) = subscribe(&core);
        assert_modules(&core, &["neighbor", "watch_node"]);
        let row = rows
            .iter()
            .find(|row| row.module_id.as_str() == "watch_node" && row.manifest_error.is_none())
            .expect("основной источник должен быть подключён");
        assert_eq!(row.source, primary.to_string_lossy());
        let mut detached = HashSet::from([row.source.as_str()]);
        for duplicate_row in &rows {
            if duplicate_row.duplicate_of.as_deref() == Some("watch_node") {
                detached.insert(duplicate_row.source.as_str());
            }
        }
        assert!(
            detached.contains(duplicate.to_str().unwrap()),
            "у нечитаемого дубля потерялась привязка"
        );
        let kept: Vec<_> = settings
            .manifest_paths
            .into_iter()
            .filter(|p| !detached.contains(p.as_str()))
            .collect();
        let saved = update_paths(&core, kept, settings.rev).expect("отключение должно сохраниться");
        assert_eq!(
            saved.manifest_paths,
            [neighbor.to_string_lossy().into_owned()]
        );
        assert_modules(&core, &["neighbor"]);
        assert!(messages.0.lock().unwrap().iter().any(|message| {
            matches!(message, CoreMessageBody::ModuleRemoved { id } if id.as_str() == "watch_node")
        }), "интерфейс должен узнать об отключении до возврата команды");

        fs::rename(&unavailable, &duplicate).unwrap();
        core.block_on(async { tokio::time::timeout(DEADLINE, core.handle.rescan()).await })
            .unwrap();
        assert_modules(&core, &["neighbor"]);
        assert!(primary.join("pc-module.json").is_file() && duplicate.is_file());
        shutdown(&core);
    }

    let core = start(dir.path());
    let (_, settings, _) = subscribe(&core);
    assert_eq!(
        settings.manifest_paths,
        [neighbor.to_string_lossy().into_owned()]
    );
    assert_modules(&core, &["neighbor"]);
    shutdown(&core);
}

#[test]
fn temporarily_missing_configured_file_keeps_its_module_during_grace_period() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("monitor.json");
    let unavailable = dir.path().join("monitor.hidden");
    write_manifest(&source, "test_monitor");
    write_settings(dir.path(), &[&source]);

    let core = start(dir.path());
    let (messages, _, _) = subscribe(&core);
    let id = ModuleId::new("test_monitor");
    let original = core.store.slot(&id).expect("манифест загружен");
    fs::rename(&source, &unavailable).unwrap();

    core.block_on(async {
        tokio::time::timeout(DEADLINE, async {
            core.handle.rescan().await;
            core.handle.rescan().await;
        })
        .await
    })
    .unwrap();
    assert!(Arc::ptr_eq(
        &original,
        &core
            .store
            .slot(&id)
            .expect("слот сохранён на время пропажи")
    ));
    assert!(
        messages.0.lock().unwrap().iter().any(|message| {
            matches!(message, CoreMessageBody::AgentsChanged { agents } if agents.iter().any(|row|
            row.source == source.to_string_lossy() && row.manifest_error.is_some()))
        }),
        "сканирование должно было заметить недоступность файла"
    );

    fs::rename(&unavailable, &source).unwrap();
    core.block_on(async { tokio::time::timeout(DEADLINE, core.handle.rescan()).await })
        .unwrap();
    assert!(Arc::ptr_eq(
        &original,
        &core.store.slot(&id).expect("слот сохранён после возврата")
    ));
    assert!(!messages.0.lock().unwrap().iter().any(|message| {
        matches!(message, CoreMessageBody::ModuleRemoved { id: removed } if removed == &id)
    }));
    shutdown(&core);
}

#[cfg(windows)]
#[test]
fn locked_settings_file_does_not_apply_detach_until_retry_succeeds() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("monitor.json");
    write_manifest(&source, "test_monitor");
    write_settings(dir.path(), &[&source]);
    let path = dir.path().join("settings.json");
    let old = fs::read(&path).unwrap();
    let core = start(dir.path());
    let (messages, settings, _) = subscribe(&core);

    // FILE_SHARE_READ позволяет прочитать файл и запрещает атомарную замену открытого файла.
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    assert!(update_paths(&core, vec![], settings.rev).is_err());
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_modules(&core, &["test_monitor"]);
    assert!(!messages
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|m| matches!(m, CoreMessageBody::ModuleRemoved { .. })));
    drop(lock);

    let (_, settings, _) = subscribe(&core);
    assert_eq!(
        settings.manifest_paths,
        [source.to_string_lossy().into_owned()]
    );
    let retry = update_paths(&core, vec![], settings.rev)
        .expect("разблокированный файл позволяет отключить модуль");
    assert!(retry.manifest_paths.is_empty());
    assert_modules(&core, &[]);
    shutdown(&core);
}

#[derive(Default)]
struct RecordingOs(Mutex<Vec<TrayView>>);

impl OsPort for RecordingOs {
    fn tray(&self, view: &TrayView) {
        self.0.lock().unwrap().push(view.clone());
    }
}

#[test]
fn detach_clears_removed_module_from_tray_worst_status() {
    let dir = tempfile::tempdir().unwrap();
    let healthy = dir.path().join("healthy.json");
    let broken = dir.path().join("broken.json");
    write_manifest(&healthy, "healthy_mod");
    write_manifest(&broken, "broken_mod");
    write_settings(dir.path(), &[&healthy, &broken]);

    let os = Arc::new(RecordingOs::default());
    let core = pc_core::start(dir.path().to_path_buf(), os.clone(), SinkHolder::new(), vec![]);
    let (_, settings, _) = subscribe(&core);

    let make_status = |s: Status5| Status {
        status: s,
        status_text: s.as_str().into(),
        status_detail: String::new(),
        guard: None,
        uptime_sec: None,
        restarts_24h: None,
        last_restart: None,
        restart_hint: String::new(),
        health_24h: None,
        procs: Vec::new(),
    };
    core.store.set_override(&ModuleId::new("healthy_mod"), Some(make_status(Status5::Ok)));
    core.store.set_override(&ModuleId::new("broken_mod"), Some(make_status(Status5::Degraded)));
    // Дождаться flush в outbox (интервал 100 мс).
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(os.0.lock().unwrap().last().unwrap().worst, Some(Status5::Degraded));

    let kept = vec![healthy.to_string_lossy().into_owned()];
    update_paths(&core, kept, settings.rev).expect("отключение модуля должно пройти");
    assert_modules(&core, &["healthy_mod"]);
    let trays = os.0.lock().unwrap();
    let last = trays.last().expect("трей должен был обновиться");
    assert_eq!(last.worst, Some(Status5::Ok));
    assert_eq!(last.modules.len(), 1);
    assert_eq!(last.modules[0].id.as_str(), "healthy_mod");
    drop(trays);
    shutdown(&core);
}

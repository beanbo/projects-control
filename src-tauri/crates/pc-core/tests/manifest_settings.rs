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

#[derive(Default)]
struct RecordingHook {
    views: Mutex<Vec<(String, String, bool)>>,
}

impl pc_core::FeatureHook for RecordingHook {
    fn feature(&self) -> &'static str {
        "rec"
    }
    fn on_module_changed(&self, _id: &ModuleId, _manifest: Option<Arc<pc_contract::manifest::Manifest>>) {}
    fn on_view_changed(&self, id: &ModuleId, tab: &str, open: bool) {
        self.views.lock().unwrap().push((id.as_str().to_string(), tab.to_string(), open));
    }
}

#[test]
fn view_changed_closes_previous_and_hidden_pauses_hook() {
    let dir = tempfile::tempdir().unwrap();
    let m1 = dir.path().join("m1.json");
    let m2 = dir.path().join("m2.json");
    write_manifest(&m1, "alpha");
    write_manifest(&m2, "beta");
    write_settings(dir.path(), &[&m1, &m2]);

    let hook = Arc::new(RecordingHook::default());
    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), SinkHolder::new(), vec![hook.clone()]);
    let _ = subscribe(&core);

    core.block_on(async {
        core.handle.view_changed(Some(ModuleId::new("alpha")), Some("tickets".into()), None).await;
        core.handle.view_changed(Some(ModuleId::new("beta")), Some("events".into()), None).await;
        core.handle.set_hidden(true).await;
        core.handle.set_hidden(false).await;
        core.handle.view_changed(None, None, None).await;
        // Барьер FIFO-канала ядра: ждём обработки всех предыдущих fire-and-forget сообщений.
        core.handle.mark_read(Some(vec![])).await;
    });
    let events = hook.views.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![
            ("alpha".into(), "tickets".into(), true),
            ("alpha".into(), "tickets".into(), false),
            ("beta".into(), "events".into(), true),
            ("beta".into(), "events".into(), false),
            ("beta".into(), "events".into(), true),
            ("beta".into(), "events".into(), false),
        ]
    );
    shutdown(&core);
}

#[test]
fn maintenance_state_propagates_to_events_and_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let m1 = dir.path().join("m1.json");
    write_manifest(&m1, "alpha");
    write_settings(dir.path(), &[&m1]);

    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), SinkHolder::new(), vec![]);
    let (msgs, _, _) = subscribe(&core);

    core.block_on(async {
        core.handle.set_maintenance(true, 0).await;
        core.handle.set_maintenance(false, 45).await;
    });
    std::thread::sleep(Duration::from_millis(50));
    let list = msgs.0.lock().unwrap().clone();
    assert!(list.iter().any(|m| matches!(m, CoreMessageBody::MaintenanceChanged { maintenance } if maintenance.active && maintenance.until_ms.is_none())));
    assert!(list.iter().any(|m| matches!(m, CoreMessageBody::MaintenanceChanged { maintenance } if !maintenance.active && maintenance.until_ms.is_some())));

    // Новый Snapshot также несёт активное grace-окно.
    let msgs2 = Arc::new(Messages::default());
    core.block_on(async { core.handle.subscribe(msgs2.clone()).await });
    let has_grace = msgs2.0.lock().unwrap().iter().any(|m| {
        matches!(m, CoreMessageBody::Snapshot { maintenance, .. } if !maintenance.active && maintenance.until_ms.is_some())
    });
    assert!(has_grace, "Snapshot должен содержать активное окно стабилизации");
    shutdown(&core);
}

/// Встроенный HTTP-агент на loopback для проверки `apply_reload` и отката `edits_discard` через `PUT prev`.
#[test]
fn reload_edits_and_discard_rollback_via_put() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let puts: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let actions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let puts_srv = puts.clone();
    let actions_srv = actions.clone();
    let stop_srv = stop.clone();

    listener.set_nonblocking(true).unwrap();
    let srv = std::thread::spawn(move || {
        while !stop_srv.load(std::sync::atomic::Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("");
            let path = parts.next().unwrap_or("");
            let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let (status, resp) = match (method, path) {
                ("GET", "/status") => ("200 OK", r#"{"status":"ok","status_text":"В сети","status_detail":"ok"}"#.to_string()),
                ("GET", "/vars") => (
                    "200 OK",
                    r#"[{"name":"MODE","value":"old_val","secret":false,"source":".env","apply":"reload","hot":true,"type":"string","writable":true}]"#.to_string(),
                ),
                ("GET", "/actions") => (
                    "200 OK",
                    r#"[{"id":"restart","label":"Перезапустить","kind":"primary","confirm":{"body":"r","verb":"R"},"timeout_sec":30},{"id":"reload","label":"Перезагрузить","kind":"default","timeout_sec":30}]"#.to_string(),
                ),
                ("GET", p) if p.starts_with("/events") => ("200 OK", "[]".to_string()),
                ("GET", "/data") => ("200 OK", r#"{"counters":[]}"#.to_string()),
                ("PUT", p) if p.starts_with("/vars/") => {
                    let name = p.trim_start_matches("/vars/").to_string();
                    let val = serde_json::from_str::<serde_json::Value>(body)
                        .ok()
                        .and_then(|v| v.get("value").and_then(|x| x.as_str()).map(str::to_string))
                        .unwrap_or_default();
                    puts_srv.lock().unwrap().push((name, val));
                    ("200 OK", r#"{"applied":"reload_required"}"#.to_string())
                }
                ("POST", p) if p.starts_with("/actions/") => {
                    let aid = p.trim_start_matches("/actions/").to_string();
                    actions_srv.lock().unwrap().push(aid);
                    ("200 OK", r#"{"job":"j1"}"#.to_string())
                }
                ("GET", "/jobs/j1") => ("200 OK", r#"{"state":"done","output":"reloaded"}"#.to_string()),
                _ => ("404 Not Found", "{}".to_string()),
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("mod1.json");
    fs::write(
        &manifest,
        json!({
            "id": "mod1",
            "name": "Mod One",
            "type": "test",
            "transport": { "kind": "http", "url": format!("http://127.0.0.1:{port}") },
            "poll_sec": { "status": 5, "events": 60, "data": 300 }
        })
        .to_string(),
    )
    .unwrap();
    write_settings(dir.path(), &[&manifest]);

    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), SinkHolder::new(), vec![]);
    let id = ModuleId::new("mod1");
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        let ready = core
            .store
            .slot(&id)
            .map(|s| s.view.lock().unwrap().vars.is_some() && s.view.lock().unwrap().actions.is_some())
            .unwrap_or(false);
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    // 1) PUT → reload_required → discard откатывает через PUT старым значением old_val и снимает метку.
    let out = core.block_on(async { core.handle.put_var(id.clone(), "MODE".into(), "new_val".into()).await }).unwrap();
    assert_eq!(out.applied, "reload_required");
    core.block_on(async { core.handle.edits_discard(id.clone()).await }).unwrap();
    assert_eq!(puts.lock().unwrap().as_slice(), &[("MODE".into(), "new_val".into()), ("MODE".into(), "old_val".into())]);
    assert!(core.store.slot(&id).unwrap().view.lock().unwrap().edits.is_empty());

    // 2) Повторный PUT → apply_reload вызывает действие `reload`, а после Done метка снимается.
    let out2 = core.block_on(async { core.handle.put_var(id.clone(), "MODE".into(), "new_val2".into()).await }).unwrap();
    assert_eq!(out2.applied, "reload_required");
    let job = core.block_on(async { core.handle.apply_reload(id.clone(), true).await }).unwrap();
    assert_eq!(job.action_id, "reload");
    assert_eq!(actions.lock().unwrap().as_slice(), &["reload".to_string()]);
    let wait = std::time::Instant::now();
    while wait.elapsed() < Duration::from_secs(5) {
        if core.store.slot(&id).unwrap().view.lock().unwrap().edits.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(core.store.slot(&id).unwrap().view.lock().unwrap().edits.is_empty(), "метка reload_required должна сняться после Done");

    shutdown(&core);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = srv.join();
}

/// Проверка `GET /jobs` (C13): после перезапуска пульта актор подхватывает активный job агента,
/// доводит его до завершения и снимает привязанную метку в `edits.json`.
#[test]
fn recovers_active_job_from_agent_after_restart() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let job_polls = Arc::new(AtomicUsize::new(0));
    let stop_srv = stop.clone();
    let polls_srv = job_polls.clone();

    listener.set_nonblocking(true).unwrap();
    let srv = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("");
            let path = parts.next().unwrap_or("");
            let (status, resp) = match (method, path) {
                ("GET", "/status") => ("200 OK", r#"{"status":"ok","status_text":"В сети","status_detail":"ok"}"#.to_string()),
                ("GET", "/vars") => ("200 OK", "[]".to_string()),
                ("GET", "/actions") => (
                    "200 OK",
                    r#"[{"id":"restart","label":"Перезапустить","kind":"primary","confirm":{"body":"r","verb":"R"},"timeout_sec":30}]"#.to_string(),
                ),
                ("GET", p) if p.starts_with("/events") => ("200 OK", "[]".to_string()),
                ("GET", "/data") => ("200 OK", r#"{"counters":[]}"#.to_string()),
                ("GET", "/jobs") => (
                    "200 OK",
                    r#"[{"job":"j-live","action":"restart","state":"running","started":"2026-12-16T10:00:00Z"}]"#.to_string(),
                ),
                ("GET", "/jobs/j-live") => {
                    let count = polls_srv.fetch_add(1, Ordering::SeqCst) + 1;
                    if count == 1 {
                        ("200 OK", r#"{"state":"running","output":"restarting..."}"#.to_string())
                    } else {
                        ("200 OK", r#"{"state":"done","output":"restarted ok"}"#.to_string())
                    }
                }
                _ => ("404 Not Found", "{}".to_string()),
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nX-PC-Contract: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("mod2.json");
    fs::write(
        &manifest,
        json!({
            "id": "mod2",
            "name": "Mod Two",
            "type": "test",
            "transport": { "kind": "http", "url": format!("http://127.0.0.1:{port}") },
            "poll_sec": { "status": 5, "events": 60, "data": 300 }
        })
        .to_string(),
    )
    .unwrap();
    write_settings(dir.path(), &[&manifest]);
    // Записываем «оставшуюся» с прошлого сеанса метку правки с привязкой к j-live.
    fs::write(
        dir.path().join("edits.json"),
        json!({
            "schema": 1,
            "modules": {
                "mod2": {
                    "vars": {
                        "PORT": {
                            "ts": "2026-12-16T09:59:00Z",
                            "applied": "restart_required",
                            "prev": "8000",
                            "preview": "8001",
                            "job": "j-live"
                        }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), SinkHolder::new(), vec![]);
    let id = ModuleId::new("mod2");
    let wait = std::time::Instant::now();
    let mut cleared = false;
    while wait.elapsed() < Duration::from_secs(6) {
        if job_polls.load(Ordering::SeqCst) >= 2 {
            let empty_edits = core
                .store
                .slot(&id)
                .map(|s| s.view.lock().unwrap().edits.is_empty())
                .unwrap_or(false);
            if empty_edits {
                cleared = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    assert!(job_polls.load(Ordering::SeqCst) >= 2, "актор должен был подхватить j-live через GET /jobs");
    assert!(cleared, "метка в edits.json должна сняться после завершения восстановленного job");

    shutdown(&core);
    stop.store(true, Ordering::SeqCst);
    let _ = srv.join();
}

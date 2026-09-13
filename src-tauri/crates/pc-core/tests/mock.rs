//! Интеграция против `tools/mock-agent.mjs` (feature `integration`, пропуск без запущенного mock).
//! Проверяет ядро end-to-end: `/status` → плитка, `_mock/down` → breaker → `suspect` «Агент не отвечает» → `up` → возврат.
#![cfg(feature = "integration")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use std::collections::HashMap;
use std::sync::Mutex;

use pc_core::ids::ModuleId;
use pc_core::ports::{NullOs, OsPort, ToastRequest};

/// OsPort, считающий тосты по модулям (приёмка 2).
#[derive(Default)]
struct CountingOs {
    toasts: Mutex<HashMap<String, u32>>,
}
impl OsPort for CountingOs {
    fn toast(&self, req: ToastRequest) {
        *self.toasts.lock().unwrap().entry(req.module_id.as_str().to_string()).or_insert(0) += 1;
    }
}
impl CountingOs {
    fn count(&self, id: &str) -> u32 {
        self.toasts.lock().unwrap().get(id).copied().unwrap_or(0)
    }
}

fn write_settings(dir: &Path, manifest: &Path, quiet_hours: bool, err: bool, guard: bool) {
    let mp = serde_json::to_string(&manifest.to_string_lossy()).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(
            r#"{{"schema":1,"manifest_paths":[{mp}],"toasts":{{"enabled":true,"err":{err},"guard":{guard},"warn":false,"biz":false,"quiet_hours":{quiet_hours},"sound":false}}}}"#
        ),
    )
    .unwrap();
}

const MOCK: &str = "127.0.0.1:8180";

fn reachable() -> bool {
    TcpStream::connect_timeout(&MOCK.parse().unwrap(), Duration::from_millis(300)).is_ok()
}

/// Простой HTTP-запрос к mock без внешних зависимостей.
fn http(method: &str, path: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&MOCK.parse().unwrap(), Duration::from_millis(500)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
    s.write_all(req.as_bytes()).ok()?;
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    Some(buf)
}

fn write_fixture(dir: &Path) {
    write_fixture_id(dir, "print", "http://127.0.0.1:8180/print");
}

fn write_fixture_id(dir: &Path, id: &str, url: &str) {
    let manifest = dir.join(format!("{id}.json"));
    std::fs::write(
        &manifest,
        format!(
            r#"{{"id":"{id}","name":"{id}","type":"bot","transport":{{"kind":"http","url":"{url}"}},"poll_sec":{{"status":5,"events":60,"data":300}},"logs":[{{"name":"syslog (1,4 ГБ)"}}]}}"#
        ),
    )
    .unwrap();
    let mp = serde_json::to_string(&manifest.to_string_lossy()).unwrap();
    std::fs::write(dir.join("settings.json"), format!(r#"{{"schema":1,"manifest_paths":[{mp}]}}"#)).unwrap();
}

fn wait_status(core: &pc_core::PcCore, id: &ModuleId, pred: impl Fn(&pc_contract::model::Status) -> bool, timeout: Duration) -> Option<pc_contract::model::Status> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Some(slot) = core.store.slot(id) {
            if let Some(s) = slot.composed_status() {
                if pred(&s) {
                    return Some(s);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    core.store.slot(id).and_then(|s| s.composed_status())
}

#[test]
fn down_then_up_via_mock() {
    if !reachable() {
        eprintln!("mock не запущен (npm run mock) — тест пропущен");
        return;
    }
    let _ = http("POST", "/_mock/up/print");
    let _ = http("POST", "/_mock/status/print?status=");

    let dir = tempfile::tempdir().unwrap();
    write_fixture(dir.path());
    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), pc_core::ports::SinkHolder::new(), vec![]);
    let id = ModuleId::new("print");

    // Первый статус — ok.
    let s = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Ok, Duration::from_secs(6));
    assert!(s.is_some() && s.unwrap().status == pc_contract::model::Status5::Ok, "ожидали ok при живом агенте");

    // Убить агент и форсировать 3 опроса → breaker открывается.
    let _ = http("POST", "/_mock/down/print");
    for _ in 0..3 {
        core.block_on(async {
            core.handle.module_refresh(id.clone()).await;
        });
        std::thread::sleep(Duration::from_millis(400));
    }
    let s = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Suspect, Duration::from_secs(5)).expect("статус есть");
    assert_eq!(s.status, pc_contract::model::Status5::Suspect, "после 3 неудач — suspect");
    assert_eq!(s.status_text, "Агент не отвечает");

    // Поднять агент — возврат к ok.
    let _ = http("POST", "/_mock/up/print");
    for _ in 0..2 {
        core.block_on(async {
            core.handle.module_refresh(id.clone()).await;
        });
        std::thread::sleep(Duration::from_millis(400));
    }
    let s = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Ok, Duration::from_secs(6)).expect("статус есть");
    assert_eq!(s.status, pc_contract::model::Status5::Ok, "после up — снова ok");

    core.block_on(async { core.handle.shutdown().await });
}

fn edits_of(core: &pc_core::PcCore, id: &ModuleId) -> Vec<pc_core::view::EditView> {
    core.store.slot(id).map(|s| s.view.lock().unwrap().edits.clone()).unwrap_or_default()
}

/// Приёмка 3: hot-переменная `restart` → PUT → метка → apply_restart → job → Done → метка снята.
#[test]
fn acceptance3_hot_var_restart() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    let _ = http("POST", "/_mock/up/print");
    let dir = tempfile::tempdir().unwrap();
    write_fixture(dir.path());
    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), pc_core::ports::SinkHolder::new(), vec![]);
    let id = ModuleId::new("print");
    // Дождаться прайма (vars/actions загружены после первого статуса).
    let _ = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Ok, Duration::from_secs(6));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        let has_vars = core.store.slot(&id).and_then(|s| s.view.lock().unwrap().vars.clone()).map(|v| !v.is_empty()).unwrap_or(false);
        if has_vars {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    // PUT hot-переменной с apply: restart.
    let out = core.block_on(async { core.handle.put_var(id.clone(), "WEBAPP_PUBLIC_URL".into(), "https://new.example".into()).await }).expect("put ok");
    assert_eq!(out.applied, "restart_required");
    // Метка появилась.
    let marks = edits_of(&core, &id);
    assert!(marks.iter().any(|e| e.name == "WEBAPP_PUBLIC_URL" && e.applied == "restart_required"), "нет метки: {marks:?}");

    // Перезапустить и применить → job.
    let job = core.block_on(async { core.handle.apply_restart(id.clone(), true).await }).expect("apply ok");
    assert!(!job.job.is_empty());
    // Дождаться Done (mock завершает job через ~1.8 с) → метка снята.
    let start = Instant::now();
    let mut cleared = false;
    while start.elapsed() < Duration::from_secs(6) {
        if edits_of(&core, &id).iter().all(|e| e.name != "WEBAPP_PUBLIC_URL") {
            cleared = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(cleared, "метка не снята после Done: {:?}", edits_of(&core, &id));

    core.block_on(async { core.handle.shutdown().await });
}

/// Приёмка 2: убить агент → ровно 1 тост; up → down → второй; при `{err:false}` — ноль.
#[test]
fn acceptance2_toast_on_agent_down() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    let _ = http("POST", "/_mock/up/print");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("print.json");
    std::fs::write(
        &manifest,
        r#"{"id":"print","name":"print","type":"bot","transport":{"kind":"http","url":"http://127.0.0.1:8180/print"},"poll_sec":{"status":5,"events":60,"data":300}}"#,
    )
    .unwrap();
    // Заводские: err+guard, тихие часы выключены (тест идёт в любое время суток).
    write_settings(dir.path(), &manifest, false, true, true);
    let os = Arc::new(CountingOs::default());
    let core = pc_core::start(dir.path().to_path_buf(), os.clone(), pc_core::ports::SinkHolder::new(), vec![]);
    let id = ModuleId::new("print");
    let _ = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Ok, Duration::from_secs(6));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(os.count("print"), 0, "при живом агенте тостов нет");

    // Убить → 3 опроса → 1 тост «Агент не отвечает».
    let _ = http("POST", "/_mock/down/print");
    for _ in 0..3 {
        core.block_on(async { core.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(os.count("print"), 1, "ровно один тост на обрыв");

    // Поднять (link up — без тоста), затем снова убить → второй тост.
    let _ = http("POST", "/_mock/up/print");
    for _ in 0..2 {
        core.block_on(async { core.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    let _ = http("POST", "/_mock/down/print");
    for _ in 0..3 {
        core.block_on(async { core.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(os.count("print"), 2, "повторный обрыв → второй тост");

    let _ = http("POST", "/_mock/up/print");
    core.block_on(async { core.handle.shutdown().await });
}

/// Приёмка 2 (вариант): `{err:false, guard:true}` + обрыв → ноль тостов (потеря связи по `err`).
#[test]
fn acceptance2_err_off_no_toast() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    let _ = http("POST", "/_mock/up/print");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("print.json");
    std::fs::write(
        &manifest,
        r#"{"id":"print","name":"print","type":"bot","transport":{"kind":"http","url":"http://127.0.0.1:8180/print"},"poll_sec":{"status":5,"events":60,"data":300}}"#,
    )
    .unwrap();
    write_settings(dir.path(), &manifest, false, false, true); // err off
    let os = Arc::new(CountingOs::default());
    let core = pc_core::start(dir.path().to_path_buf(), os.clone(), pc_core::ports::SinkHolder::new(), vec![]);
    let id = ModuleId::new("print");
    let _ = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Ok, Duration::from_secs(6));

    let _ = http("POST", "/_mock/down/print");
    for _ in 0..3 {
        core.block_on(async { core.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(os.count("print"), 0, "err выключен → потеря связи только в центр");

    let _ = http("POST", "/_mock/up/print");
    core.block_on(async { core.handle.shutdown().await });
}

/// Приёмка 5: тост не при запуске. `last` каналов переживает перезапуски ядра (seen-events.json).
#[test]
fn acceptance5_no_toast_on_restart() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    let _ = http("POST", "/_mock/up/print");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("print.json");
    std::fs::write(
        &manifest,
        r#"{"id":"print","name":"print","type":"bot","transport":{"kind":"http","url":"http://127.0.0.1:8180/print"},"poll_sec":{"status":5,"events":60,"data":300}}"#,
    )
    .unwrap();
    write_settings(dir.path(), &manifest, false, true, true);
    let id = ModuleId::new("print");

    let cycle = |down_after: bool, refresh: u32| -> u32 {
        let os = Arc::new(CountingOs::default());
        let core = pc_core::start(dir.path().to_path_buf(), os.clone(), pc_core::ports::SinkHolder::new(), vec![]);
        let _ = wait_status(&core, &id, |_| true, Duration::from_secs(6));
        for _ in 0..refresh {
            core.block_on(async { core.handle.module_refresh(id.clone()).await });
            std::thread::sleep(Duration::from_millis(400));
        }
        std::thread::sleep(Duration::from_millis(300));
        let c = os.count("print");
        if down_after {
            let _ = http("POST", "/_mock/down/print");
            for _ in 0..3 {
                core.block_on(async { core.handle.module_refresh(id.clone()).await });
                std::thread::sleep(Duration::from_millis(400));
            }
        }
        core.block_on(async { core.handle.shutdown().await });
        std::thread::sleep(Duration::from_millis(200));
        c
    };

    // 1) первый старт, агент жив → 0.
    assert_eq!(cycle(false, 1), 0, "первый запуск — ноль");
    // 2) перезапуск без изменений → 0; затем убить агент (down_after) → тост в этом сеансе, но считаем до убийства.
    assert_eq!(cycle(true, 1), 0, "перезапуск без изменений — ноль");
    // теперь агент лежит, last.link=down сохранён.
    // 3) старт при лежащем агенте → 0 (last.link==down, строка без decide).
    let os3 = Arc::new(CountingOs::default());
    let core3 = pc_core::start(dir.path().to_path_buf(), os3.clone(), pc_core::ports::SinkHolder::new(), vec![]);
    let _ = wait_status(&core3, &id, |_| true, Duration::from_secs(6));
    for _ in 0..3 {
        core3.block_on(async { core3.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(os3.count("print"), 0, "перезапуск при лежащем агенте — ноль тостов");
    // поднять агент (link up, без тоста), сохранить last.link=up
    let _ = http("POST", "/_mock/up/print");
    for _ in 0..2 {
        core3.block_on(async { core3.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    assert_eq!(os3.count("print"), 0, "восстановление связи — без тоста");
    core3.block_on(async { core3.handle.shutdown().await });
    std::thread::sleep(Duration::from_millis(200));

    // 4) агент падает, пока приложение не работает → следующий старт даёт 1 тост.
    let _ = http("POST", "/_mock/down/print");
    let os5 = Arc::new(CountingOs::default());
    let core5 = pc_core::start(dir.path().to_path_buf(), os5.clone(), pc_core::ports::SinkHolder::new(), vec![]);
    let _ = wait_status(&core5, &id, |_| true, Duration::from_secs(6));
    for _ in 0..3 {
        core5.block_on(async { core5.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(os5.count("print"), 1, "падение в офлайне → один тост при старте");
    let _ = http("POST", "/_mock/up/print");
    core5.block_on(async { core5.handle.shutdown().await });
}

/// Шаг 4: `settings_update` — добавление пути (ModuleAdded), устаревший base → stale, реконфигурация опроса.
#[test]
fn settings_update_stale_and_add_path() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let print = dir.path().join("print.json");
    std::fs::write(&print, r#"{"id":"print","name":"print","type":"bot","transport":{"kind":"http","url":"http://127.0.0.1:8180/print"},"poll_sec":{"status":5}}"#).unwrap();
    let cherry = dir.path().join("cherry.json");
    std::fs::write(&cherry, r#"{"id":"cherry","name":"cherry","type":"bot","transport":{"kind":"http","url":"http://127.0.0.1:8180/cherry"},"poll_sec":{"status":5}}"#).unwrap();
    let p = serde_json::to_string(&print.to_string_lossy()).unwrap();
    std::fs::write(dir.path().join("settings.json"), format!(r#"{{"schema":1,"manifest_paths":[{p}]}}"#)).unwrap();

    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), pc_core::ports::SinkHolder::new(), vec![]);
    let _ = wait_status(&core, &ModuleId::new("print"), |_| true, Duration::from_secs(6));
    assert!(core.store.slot(&ModuleId::new("cherry")).is_none());

    // Устаревший base с manifest_paths → stale, файл не тронут.
    let stale = core.block_on(async {
        core.handle.settings_update(serde_json::json!({ "manifest_paths": [print.to_string_lossy(), cherry.to_string_lossy()] }), 999).await
    });
    assert!(stale.is_err() && stale.unwrap_err().code == "stale");

    // Актуальный base (rev=1) → путь добавлен, cherry появился.
    let ok = core.block_on(async {
        core.handle.settings_update(serde_json::json!({ "manifest_paths": [print.to_string_lossy(), cherry.to_string_lossy()] }), 1).await
    });
    assert!(ok.is_ok(), "{ok:?}");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) && core.store.slot(&ModuleId::new("cherry")).is_none() {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(core.store.slot(&ModuleId::new("cherry")).is_some(), "cherry добавлен");

    // Реконфигурация опроса (без ошибок).
    let rev = ok.unwrap().rev;
    let r = core.block_on(async { core.handle.settings_update(serde_json::json!({ "poll": { "status_sec": 60 } }), rev).await });
    assert!(r.is_ok());
    assert_eq!(r.unwrap().poll.status_sec, 60);

    core.block_on(async { core.handle.shutdown().await });
}

/// Шаг 4: токен уходит заголовком `X-PC-Token` только модулю с `auth: token` (свой mock c MOCK_TOKEN).
/// Порт нарочно вне реестра модулей владельца: на 8181 слушает настоящий агент,
/// и тест, не сумев занять порт, молча разговаривал с ним и падал на «без токена — suspect».
#[test]
fn token_auth_header() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    // Отдельный mock с токеном на 8199.
    let mock_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tools/mock-agent.mjs");
    let mut child = match std::process::Command::new("node")
        .arg(mock_path)
        .env("MOCK_PORT", "8199")
        .env("MOCK_TOKEN", "sekret")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => {
            eprintln!("node недоступен — тест пропущен");
            return;
        }
    };
    // дождаться подъёма
    for _ in 0..30 {
        if TcpStream::connect_timeout(&"127.0.0.1:8199".parse().unwrap(), Duration::from_millis(200)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let dir = tempfile::tempdir().unwrap();
    let m = dir.path().join("print.json");
    std::fs::write(&m, r#"{"id":"print","name":"print","type":"bot","transport":{"kind":"http","url":"http://127.0.0.1:8199/print","auth":"token"},"poll_sec":{"status":5}}"#).unwrap();
    let p = serde_json::to_string(&m.to_string_lossy()).unwrap();
    std::fs::write(dir.path().join("settings.json"), format!(r#"{{"schema":1,"manifest_paths":[{p}]}}"#)).unwrap();

    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), pc_core::ports::SinkHolder::new(), vec![]);
    let id = ModuleId::new("print");
    // Без токена: 401 → Auth → breaker → suspect.
    for _ in 0..3 {
        core.block_on(async { core.handle.module_refresh(id.clone()).await });
        std::thread::sleep(Duration::from_millis(400));
    }
    let s1 = core.store.slot(&id).and_then(|s| s.composed_status());
    assert!(s1.map(|s| s.status == pc_contract::model::Status5::Suspect).unwrap_or(false), "без токена — suspect (401)");

    // Задать токен → заголовок уходит → ok.
    let set = core.block_on(async { core.handle.agent_token_set(id.clone(), "sekret".into()).await });
    assert!(set.is_ok(), "{set:?}");
    let ok = wait_status(&core, &id, |s| s.status == pc_contract::model::Status5::Ok, Duration::from_secs(6));
    core.block_on(async { core.handle.shutdown().await });
    let _ = pc_core::secrets::delete_token("print");
    let _ = child.kill();
    assert!(ok.map(|s| s.status == pc_contract::model::Status5::Ok).unwrap_or(false), "с токеном — ok (200)");
}

/// Приёмка 4 (HTTP-часть): лог с фиктивным размером 1,4 ГБ → чанк с строками, размер прокинут.
#[test]
fn acceptance4_log_tail_over_1gb() {
    if !reachable() {
        eprintln!("mock не запущен — тест пропущен");
        return;
    }
    let _ = http("POST", "/_mock/up/infobrain");
    let dir = tempfile::tempdir().unwrap();
    write_fixture_id(dir.path(), "infobrain", "http://127.0.0.1:8180/infobrain");
    let core = pc_core::start(dir.path().to_path_buf(), Arc::new(NullOs), pc_core::ports::SinkHolder::new(), vec![]);
    let id = ModuleId::new("infobrain");
    let _ = wait_status(&core, &id, |_| true, Duration::from_secs(6));

    let view = core.block_on(async { core.handle.log_tail(id.clone(), "syslog (1,4 ГБ)".into(), None).await }).expect("log_tail ok");
    assert_eq!(view.size, 1_468_006_400, "фиктивный размер 1,4 ГБ прокинут");
    assert!(!view.lines.is_empty(), "хвост непустой");

    core.block_on(async { core.handle.shutdown().await });
}

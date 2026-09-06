//! Спайки шага 0.5 (`--spike <name>` или `PC_SPIKE=<name>`): проверка внешних API без ядра.
//! `toast` обрабатывается внутри приложения (нужно окно) — здесь возвращается `None`.

use crate::os::{aumid, autostart};
use crate::profile::Identity;

pub fn run(name: &str, id: &Identity) -> Option<i32> {
    let exe = std::env::current_exe().unwrap_or_default();
    let out = |s: String| {
        println!("{s}");
        tracing::info!(spike = name, "{}", s);
    };
    match name {
        "identity" => {
            out(format!(
                "profile={:?} aumid={} clsid={} shortcut={} task={} state_dir={} webview_dir={} exe={}",
                id.profile,
                id.aumid,
                id.activator_clsid,
                id.shortcut_path().display(),
                id.task_name,
                id.state_dir().display(),
                id.webview_dir().display(),
                exe.display()
            ));
            Some(0)
        }
        "keyring" => {
            use secrecy::ExposeSecret;
            let m = "pc-spike";
            let r1 = pc_core::secrets::set_token(m, " spike-42 ");
            let r2 = pc_core::secrets::get_token(m).map(|s| s.expose_secret().to_string());
            let r3 = pc_core::secrets::delete_token(m);
            let r4 = pc_core::secrets::get_token(m).map(|_| ());
            out(format!("set={r1:?} get={r2:?} delete={r3:?} after={r4:?}"));
            Some(if r2.as_deref() == Ok("spike-42") { 0 } else { 1 })
        }
        "register" => {
            let icon = id.state_dir().join("icon.png");
            let r = aumid::register(id, &exe, &icon);
            out(format!("register={r:?}"));
            Some(if r.is_ok() { 0 } else { 1 })
        }
        "shortcut" => {
            let r = aumid::ensure_shortcut(id, &exe);
            let back = r.as_ref().ok().map(|p| aumid::read_shortcut_aumid(p));
            out(format!("shortcut={r:?} aumid_in_lnk={back:?}"));
            Some(if r.is_ok() { 0 } else { 1 })
        }
        "task-create" => {
            let r = autostart::enable(id, &exe);
            let q = autostart::query(id);
            out(format!("create={r:?} query={q:?}"));
            Some(if r.is_ok() { 0 } else { 1 })
        }
        "task-query" => {
            let q = autostart::query(id);
            out(format!("query={q:?}"));
            Some(if q.is_ok() { 0 } else { 1 })
        }
        "task-delete" => {
            let r = autostart::disable(id);
            let q = autostart::query(id);
            out(format!("delete={r:?} query={q:?}"));
            Some(if r.is_ok() && matches!(q, Ok(None)) { 0 } else { 1 })
        }
        "com-launch" | "com-launch-release" | "com-launch-dev" => {
            // CoCreateInstance(CLSCTX_LOCAL_SERVER) по CLSID профиля: при незапущенном приложении COM обязан
            // запустить `<exe> --toast-activated` из LocalServer32 (6-й пункт спайка §3.10 / D-1).
            let target = match name {
                "com-launch-release" => &crate::profile::RELEASE,
                "com-launch-dev" => &crate::profile::DEV,
                _ => id,
            };
            let clsid = crate::os::toast_activator::parse_guid(target.activator_clsid).unwrap();
            let r = crate::os::with_com(move || unsafe {
                use windows::core::{IUnknown, Interface};
                use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
                let obj: IUnknown = CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER).map_err(|e| format!("CoCreateInstance: {e}"))?;
                Ok(format!("ok, IUnknown={:p}", obj.as_raw()))
            });
            out(format!("com-launch clsid={} → {r:?}", target.activator_clsid));
            Some(if r.is_ok() { 0 } else { 1 })
        }
        "sid" => {
            out(format!("sid={:?}", autostart::current_user_sid()));
            Some(0)
        }
        "snapshot" => Some(capture_snapshot(id)),
        _ => None,
    }
}

/// Захват реального `Snapshot` ядра (8 модулей mock) → `tests/fixtures/snapshot.json` (приёмка 1, dev-фикстура).
/// Требует запущенный `npm run mock`. Пишет JSON в stdout.
fn capture_snapshot(id: &Identity) -> i32 {
    use std::sync::Mutex;
    use pc_core::{CoreMessageBody, Sink};

    struct Cap(Mutex<Option<serde_json::Value>>);
    impl Sink for Cap {
        fn send(&self, body: CoreMessageBody) {
            if matches!(body, CoreMessageBody::Snapshot { .. }) {
                let mut v = serde_json::to_value(&body).unwrap();
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("seq".into(), serde_json::json!(1));
                }
                *self.0.lock().unwrap() = Some(v);
            }
        }
    }

    let core = pc_core::start(id.state_dir(), std::sync::Arc::new(pc_core::ports::NullOs), pc_core::ports::SinkHolder::new(), vec![]);
    // Дать акторам опросить статусы.
    std::thread::sleep(std::time::Duration::from_millis(4500));
    let cap = std::sync::Arc::new(Cap(Mutex::new(None)));
    core.block_on(async {
        core.handle.subscribe(cap.clone()).await;
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    let snap = cap.0.lock().unwrap().take();
    match snap {
        Some(v) => {
            let n = v.get("modules").and_then(|m| m.as_array()).map(|a| a.len()).unwrap_or(0);
            let out = std::env::var("PC_SNAPSHOT_OUT").unwrap_or_else(|_| "tests/fixtures/snapshot.json".to_string());
            match std::fs::write(&out, serde_json::to_string_pretty(&v).unwrap()) {
                Ok(()) => eprintln!("snapshot: {n} модулей → {out}"),
                Err(e) => {
                    eprintln!("не записан {out}: {e}");
                    return 1;
                }
            }
            if n > 0 {
                0
            } else {
                1
            }
        }
        None => {
            eprintln!("snapshot не получен");
            1
        }
    }
}

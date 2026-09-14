//! Мост ядро → UI: `ChannelSink` присваивает `seq` под одним замком (ADR-5) и шлёт в `tauri::ipc::Channel`.
//! `OsAdapter` реализует `OsPort` (показ окна; трей — шаг 3).

use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::Channel;

use pc_core::ports::{FocusResult, FocusSpec, ToastRequest};
use pc_core::{CoreMessageBody, OsPort, Sink};

/// Обёртка с `seq` поверх тела сообщения ядра: `{ seq, type, ... }`.
#[derive(Serialize, Clone)]
pub struct Wire {
    seq: u64,
    #[serde(flatten)]
    body: CoreMessageBody,
}

pub struct ChannelSink {
    inner: Mutex<(u64, Channel<Wire>)>,
}

impl ChannelSink {
    pub fn new(channel: Channel<Wire>) -> ChannelSink {
        ChannelSink { inner: Mutex::new((0, channel)) }
    }
}

impl Sink for ChannelSink {
    fn send(&self, body: CoreMessageBody) {
        let mut g = self.inner.lock().unwrap();
        g.0 += 1;
        let seq = g.0;
        let _ = g.1.send(Wire { seq, body });
    }
}

/// Адаптер ОС для ядра. Шаг 1 — показ окна; трей и тосты — шаг 3.
pub struct OsAdapter;

impl OsPort for OsAdapter {
    fn show_window(&self) {
        // Зовётся из задачи ядра, поэтому только окно. Полный показ синхронно ждёт это же ядро, а такое
        // ожидание изнутри runtime паникует и убивает задачу ядра вместе со всеми акторами.
        // 14.09.2026 нажатие на тост так остановило опрос всех модулей до перезапуска пульта.
        if let Some(app) = crate::app::app_handle() {
            crate::app::show_window_only(&app);
        }
    }
    fn tray(&self, view: &pc_core::ports::TrayView) {
        crate::os::tray::update(view);
    }
    fn clipboard(&self, text: &str) -> Result<(), String> {
        let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        cb.set_text(text.to_string()).map_err(|e| e.to_string())
    }
    fn toast(&self, req: ToastRequest) {
        let id = crate::profile::identity();
        let icon = id.state_dir().join("icon.png");
        let icon_uri = format!("file:///{}", icon.to_string_lossy().replace('\\', "/"));
        let primary = req.primary.as_ref().map(|(l, a)| (l.as_str(), a.as_str()));
        let xml = crate::os::toast_xml::build(&crate::os::toast_xml::ToastSpec {
            title: &req.title,
            body: &req.body,
            module_id: req.module_id.as_str(),
            toast_id: &req.toast_id,
            primary,
            sound: req.sound,
            icon: Some(&icon_uri),
        });
        // Не на потоке окна: WinRT из фонового потока безопаснее.
        let aumid = id.aumid;
        std::thread::spawn(move || match crate::os::toast::show(aumid, &xml, crate::app::on_toast_activated) {
            Ok(()) => tracing::debug!("toast.shown"),
            Err(e) => tracing::warn!(err = %e, "toast.error"),
        });
    }
    fn focus_window(&self, spec: FocusSpec) -> FocusResult {
        crate::os::focus::focus(&spec)
    }
    fn shell_open(&self, target: &str) -> Result<(), String> {
        crate::os::focus::shell_open(target)
    }
    fn launch_claude(&self, shortcut: &str, spec: FocusSpec) -> FocusResult {
        crate::os::focus::launch_claude(shortcut, &spec)
    }
}

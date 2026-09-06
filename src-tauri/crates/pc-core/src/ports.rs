//! Порты ядра (§3.14): `Sink` (поток в UI без seq), `OsPort` (трей/тосты/окно), `FeatureHook` (маршрут к фичам).
//! Реализации живут в Tauri-слое и в crate'ах фич; ядро зависит только от трейтов.

use std::sync::Arc;

use pc_contract::manifest::Manifest;

use crate::ids::ModuleId;
use crate::view::CoreMessageBody;

/// Единственная реализация — `ChannelSink` в Tauri-слое: под одним замком присваивает `seq` и шлёт (ADR-5).
pub trait Sink: Send + Sync {
    fn send(&self, body: CoreMessageBody);
}

/// Общий держатель текущего `Sink` (переставляется при подписке). Через него шлют и outbox, и акторы (LogAppend).
#[derive(Default)]
pub struct SinkHolder {
    inner: std::sync::RwLock<Option<Arc<dyn Sink>>>,
}

impl SinkHolder {
    pub fn new() -> Arc<SinkHolder> {
        Arc::new(SinkHolder::default())
    }
    pub fn set(&self, sink: Arc<dyn Sink>) {
        *self.inner.write().unwrap() = Some(sink);
    }
    pub fn has(&self) -> bool {
        self.inner.read().unwrap().is_some()
    }
    pub fn send(&self, body: CoreMessageBody) {
        if let Some(s) = self.inner.read().unwrap().as_ref() {
            s.send(body);
        }
    }
}

/// Запрос на показ тоста (§3.10). Все строки уже прошли `sanitize_text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastRequest {
    pub toast_id: String,
    pub module_id: ModuleId,
    pub title: String,
    pub body: String,
    /// (подпись кнопки, action_id) primary-действия.
    pub primary: Option<(String, String)>,
    pub sound: bool,
}

/// Как искать окно Claude Desktop (§3.14): имя образа процесса + подстрока заголовка.
#[derive(Clone, Debug)]
pub struct FocusSpec {
    pub process: String,
    pub title_contains: String,
}

#[derive(Clone, Debug, Default)]
pub struct FocusResult {
    pub focused: bool,
    pub launched: bool,
    pub matched_process: Option<String>,
}

/// Худший статус для трея (по отправленным секциям), показ окна, буфер обмена, тосты (шаг 3), фокус/оболочка (шаг 5).
pub trait OsPort: Send + Sync {
    fn tray(&self, _worst: Option<pc_contract::model::Status5>, _tooltip: &str) {}
    fn show_window(&self) {}
    /// Положить строку в буфер (только доменные команды, §3.12). `Err` — если недоступно.
    fn clipboard(&self, _text: &str) -> Result<(), String> {
        Err("буфер недоступен".into())
    }
    /// Показать тост Windows (фоновый — ошибки проглатываются).
    fn toast(&self, _req: ToastRequest) {}
    /// Поднять окно процесса `spec.process` (только его, не браузер/терминал с «Claude», §3.14).
    fn focus_window(&self, _spec: FocusSpec) -> FocusResult {
        FocusResult::default()
    }
    /// Открыть путь/URL во внешней программе (Explorer/браузер/ярлык) через ShellExecute.
    fn shell_open(&self, _target: &str) -> Result<(), String> {
        Err("shell недоступен".into())
    }
    /// Запустить ярлык Claude Desktop и дождаться окна ≤ 15 с.
    fn launch_claude(&self, _shortcut: &str, _spec: FocusSpec) -> FocusResult {
        FocusResult::default()
    }
}

/// Маршрут от ядра к фиче (§3.14). Шаг 1 — пустой список хуков.
pub trait FeatureHook: Send + Sync {
    fn feature(&self) -> &'static str;
    fn on_module_changed(&self, id: &ModuleId, manifest: Option<Arc<Manifest>>);
    fn on_view_changed(&self, id: &ModuleId, tab: &str, open: bool);
}

/// Заглушки для тестов и раннего запуска.
pub struct NullOs;
impl OsPort for NullOs {}

pub struct NullSink;
impl Sink for NullSink {
    fn send(&self, _body: CoreMessageBody) {}
}

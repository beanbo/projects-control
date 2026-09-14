//! Нажатие на тост при работающем пульте. 14.09.2026 обработчик `ToastActivated` звал ОС-адаптер,
//! а тот синхронно ждал это же ядро: паника убила задачу ядра вместе со всеми акторами, и опрос
//! модулей встал до перезапуска. Теперь адаптер только показывает окно, а признак видимости
//! ядро снимает само. Тест проверяет именно это: ядро живо и отправило в UI и видимость, и интент.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pc_core::ids::ModuleId;
use pc_core::ports::SinkHolder;
use pc_core::view::UiIntent;
use pc_core::{CoreMessageBody, OsPort, Sink};

#[derive(Default)]
struct CountingOs {
    shown: AtomicU32,
}

impl OsPort for CountingOs {
    fn show_window(&self) {
        self.shown.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct CapSink(Mutex<Vec<CoreMessageBody>>);

impl Sink for CapSink {
    fn send(&self, body: CoreMessageBody) {
        self.0.lock().unwrap().push(body);
    }
}

#[test]
fn toast_click_keeps_core_alive_and_unhides_window() {
    let dir = tempfile::tempdir().unwrap();
    let os = Arc::new(CountingOs::default());
    let core = pc_core::start(dir.path().to_path_buf(), os.clone(), SinkHolder::new(), vec![]);
    let sink = Arc::new(CapSink::default());
    core.block_on(async {
        core.handle.subscribe(sink.clone()).await;
        core.handle.set_hidden(true).await;
        core.handle.toast_activated(UiIntent::OpenModule { id: ModuleId::new("m"), tab: "events".into() }).await;
    });

    // Ядро живо: остановка требует ответа из его цикла, и ответ приходит.
    let alive = core.block_on(async { tokio::time::timeout(Duration::from_secs(5), core.handle.shutdown()).await });
    assert!(alive.is_ok(), "ядро не ответило после нажатия на тост");

    assert_eq!(os.shown.load(Ordering::SeqCst), 1, "окно показано ровно один раз");
    let msgs = sink.0.lock().unwrap();
    let hid = msgs.iter().position(|m| matches!(m, CoreMessageBody::VisibilityChanged { hidden: true }));
    let unhid = msgs.iter().rposition(|m| matches!(m, CoreMessageBody::VisibilityChanged { hidden: false }));
    let intent = msgs.iter().rposition(|m| matches!(m, CoreMessageBody::UiIntent { .. }));
    assert!(hid.is_some(), "окно сначала было скрыто");
    assert!(unhid.is_some_and(|u| u > hid.unwrap()), "ядро само сняло признак «скрыто» после нажатия");
    assert!(intent.is_some(), "интент ушёл в UI");
}

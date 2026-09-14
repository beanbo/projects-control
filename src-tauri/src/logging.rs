//! Логи приложения (§3.15): `%APPDATA%\ProjectsControl[-dev]\logs\app.log`, ежедневная ротация, 7 файлов.
//! Уровень по умолчанию `info`, `PC_LOG=debug` — подробнее. Секреты — никогда.

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::profile::Identity;

pub fn init(id: &Identity) {
    let filter = EnvFilter::try_from_env("PC_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .max_log_files(7)
        .filename_prefix("app")
        .filename_suffix("log")
        .build(id.log_dir());
    let (writer, guard) = match appender {
        Ok(a) => {
            let (w, g) = tracing_appender::non_blocking(a);
            (Some(w), Some(g))
        }
        Err(_) => (None, None),
    };
    let file_layer = writer.map(|w| fmt::layer().with_ansi(false).with_target(true).with_writer(w));
    let stdout_layer = if cfg!(debug_assertions) { Some(fmt::layer().with_ansi(false).with_target(false)) } else { None };
    let _ = tracing_subscriber::registry().with(filter).with(file_layer).with(stdout_layer).try_init();
    if let Some(g) = guard {
        let _ = GUARD.set(std::sync::Mutex::new(Some(g)));
    }
}

/// Держатель фонового писателя логов. Пока он жив, строки уходят в файл; `flush` дожидается записи.
static GUARD: std::sync::OnceLock<std::sync::Mutex<Option<WorkerGuard>>> = std::sync::OnceLock::new();

/// Дописать накопленное на диск и закрыть писатель. Нужен при завершении сеанса Windows: после
/// ответа на `WM_ENDSESSION` процесс могут убить в любой момент, и неотписанные строки пропадут.
/// 13.09.2026 при штатном выключении ПК так пропала даже запись `session.end`.
pub fn flush() {
    if let Some(m) = GUARD.get() {
        if let Ok(mut g) = m.lock() {
            g.take();
        }
    }
}

/// Паники — в журнал. У релизной сборки нет консоли, и без хука текст паники уходит в никуда:
/// 14.09.2026 паника в задаче ядра молча остановила опрос всех модулей, а в журнале не осталось ни строки.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        tracing::error!(thread = thread.name().unwrap_or("?"), panic = %info, "panic");
        default(info);
    }));
}

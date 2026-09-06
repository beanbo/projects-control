//! Логи приложения (§3.15): `%APPDATA%\ProjectsControl[-dev]\logs\app.log`, ежедневная ротация, 7 файлов.
//! Уровень по умолчанию `info`, `PC_LOG=debug` — подробнее. Секреты — никогда.

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::profile::Identity;

pub fn init(id: &Identity) -> Option<WorkerGuard> {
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
    guard
}

//! pc-core: ядро Projects control без Tauri. Реестр акторов, транспорты, outbox, хранилище (§3).

pub mod actor;
pub mod breaker;
pub mod config;
pub mod core;
pub mod err;
pub mod flap;
pub mod handle;
pub mod ids;
pub mod io;
pub mod manifests;
pub mod notify;
pub mod outbox;
pub mod pools;
pub mod ports;
pub mod secrets;
pub mod texts;
pub mod transport;
pub mod view;
pub mod view_store;

pub mod store;

use std::path::PathBuf;
use std::sync::Arc;

pub use handle::CoreHandle;
pub use ids::ModuleId;
pub use pc_contract::model::Status5;
pub use ports::{FeatureHook, OsPort, Sink};
pub use store::settings::Settings;
pub use view::{CoreMessageBody, ModulePatch, ModuleView};
pub use view_store::ViewStore;

/// Запущенное ядро: держит runtime и поток `store` живыми.
pub struct PcCore {
    pub handle: CoreHandle,
    pub store: Arc<ViewStore>,
    rt: tokio::runtime::Runtime,
    _store_thread: Arc<store::StoreThread>,
}

impl PcCore {
    /// Заблокировать текущий поток на runtime (для тестов/CLI).
    pub fn block_on<F: std::future::Future>(&self, f: F) -> F::Output {
        self.rt.block_on(f)
    }

    /// Отдать задачу runtime ядра, не блокируя вызывающий поток (обработчики меню трея).
    pub fn spawn<F: std::future::Future<Output = ()> + Send + 'static>(&self, f: F) {
        self.rt.spawn(f);
    }
}

/// Запустить ядро: собственный tokio runtime (§3.1), репозитории, актор-оркестратор.
/// `sink` — общий держатель канала в UI (его же получают фичи для `FeatureChanged`); `hooks` — фичи (§3.14).
pub fn start(state_dir: PathBuf, os: Arc<dyn OsPort>, sink: Arc<ports::SinkHolder>, hooks: Vec<Arc<dyn FeatureHook>>) -> PcCore {
    let store_thread = Arc::new(store::StoreThread::spawn());
    let (settings, seen, edits, notices) = core::load_state(&state_dir, store_thread.clone());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(16)
        .enable_all()
        .thread_name("pc-core")
        .build()
        .expect("tokio runtime");

    let store = Arc::new(ViewStore::new());
    let pools = Arc::new(pools::Pools::new());
    let io = Arc::new(io::IoLanes::new());
    let client = transport::http::client();
    let (tx, rx) = tokio::sync::mpsc::channel(256);

    let core = core::Core::new(rx, store.clone(), pools, io, client, settings, seen, edits, os, sink, hooks, notices);
    let task = rt.spawn(core.run());
    // Если задача ядра умерла от паники, с ней уходят все акторы и опрос встаёт целиком, а окно
    // живёт как ни в чём не бывало. Хотя бы сказать об этом в журнале.
    rt.spawn(async move {
        if let Err(e) = task.await {
            if e.is_panic() {
                tracing::error!("core.panic");
            }
        }
    });

    PcCore { handle: CoreHandle::new(tx), store, rt, _store_thread: store_thread }
}

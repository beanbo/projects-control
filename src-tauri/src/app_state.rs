//! Состояние Tauri-приложения: запущенное ядро.

use std::sync::Arc;

pub struct AppState {
    pub core: pc_core::PcCore,
    pub tickets: Arc<pc_tickets::TicketsService>,
}

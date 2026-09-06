//! Дорожки блокирующего IO (§3.1, ADR-22): чужие пути (манифесты, логи, каталоги агентов) — через семафоры дорожек.
//! Шаг 1 — `foreign_cfg` для манифестов и общий помощник; дедлайны/отцепление — задел шага 2.

use std::sync::Arc;

use tokio::sync::Semaphore;

pub const FOREIGN_BG: usize = 4;
pub const FOREIGN_UI: usize = 2;
pub const FOREIGN_CFG: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignLane {
    Bg,
    Ui,
    Cfg,
}

pub struct IoLanes {
    bg: Arc<Semaphore>,
    ui: Arc<Semaphore>,
    cfg: Arc<Semaphore>,
}

impl Default for IoLanes {
    fn default() -> Self {
        IoLanes::new()
    }
}

impl IoLanes {
    pub fn new() -> IoLanes {
        IoLanes { bg: Arc::new(Semaphore::new(FOREIGN_BG)), ui: Arc::new(Semaphore::new(FOREIGN_UI)), cfg: Arc::new(Semaphore::new(FOREIGN_CFG)) }
    }

    fn sem(&self, lane: ForeignLane) -> &Arc<Semaphore> {
        match lane {
            ForeignLane::Bg => &self.bg,
            ForeignLane::Ui => &self.ui,
            ForeignLane::Cfg => &self.cfg,
        }
    }

    /// Выполнить блокирующую операцию на дорожке. Шаг 1: acquire → spawn_blocking → await.
    pub async fn run<R: Send + 'static>(&self, lane: ForeignLane, f: impl FnOnce() -> R + Send + 'static) -> R {
        let _permit = self.sem(lane).clone().acquire_owned().await.expect("semaphore");
        tokio::task::spawn_blocking(f).await.expect("blocking task")
    }
}

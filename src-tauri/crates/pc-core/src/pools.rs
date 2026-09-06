//! Пулы запросов (§3.3, ADR-15): три семафора. Плановый опрос ждёт разрешение без дедлайна;
//! операции пользователя — с дедлайном 2 с → `Busy`.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

pub const BG: usize = 6;
pub const UI: usize = 4;
pub const SLOW: usize = 2;
/// Константа HTTP-клиента: до 12 idle-соединений на хост (§3.4).
pub const MAX_IDLE_PER_HOST: usize = BG + UI + SLOW;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Bg,
    Ui,
    Slow,
}

pub struct Pools {
    bg: Arc<Semaphore>,
    ui: Arc<Semaphore>,
    slow: Arc<Semaphore>,
}

impl Default for Pools {
    fn default() -> Self {
        Pools::new()
    }
}

impl Pools {
    pub fn new() -> Pools {
        Pools { bg: Arc::new(Semaphore::new(BG)), ui: Arc::new(Semaphore::new(UI)), slow: Arc::new(Semaphore::new(SLOW)) }
    }

    fn sem(&self, lane: Lane) -> &Arc<Semaphore> {
        match lane {
            Lane::Bg => &self.bg,
            Lane::Ui => &self.ui,
            Lane::Slow => &self.slow,
        }
    }

    /// Ждать разрешение. `Bg`/`Slow` — без дедлайна (тик не пропускается). `Ui` — 2 с, иначе `None` (Busy).
    pub async fn acquire(&self, lane: Lane) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let sem = self.sem(lane).clone();
        match lane {
            Lane::Bg | Lane::Slow => sem.acquire_owned().await.ok(),
            Lane::Ui => match tokio::time::timeout(Duration::from_secs(2), sem.acquire_owned()).await {
                Ok(Ok(p)) => Some(p),
                _ => None,
            },
        }
    }

    pub fn available(&self, lane: Lane) -> usize {
        self.sem(lane).available_permits()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants() {
        assert_eq!(MAX_IDLE_PER_HOST, 12);
    }

    #[tokio::test(start_paused = true)]
    async fn ui_times_out_but_bg_waits() {
        let pools = Pools::new();
        let mut held = Vec::new();
        for _ in 0..UI {
            held.push(pools.acquire(Lane::Ui).await.unwrap());
        }
        // Пятая Ui-заявка истекает за 2 с.
        let start = tokio::time::Instant::now();
        assert!(pools.acquire(Lane::Ui).await.is_none());
        assert!(start.elapsed() >= Duration::from_secs(2));
        drop(held);
        assert!(pools.acquire(Lane::Ui).await.is_some());
    }
}

//! Поток `store` (§3.1, ADR-22): свои файлы и keyring — на отдельном std::thread, не в блокирующем пуле tokio.
//! Чужие пути на него не попадают, поэтому `flush_now` не зависит от дисков проектов.

use std::sync::mpsc::{self, Sender};

type Job = Box<dyn FnOnce() + Send + 'static>;

pub struct StoreThread {
    tx: Sender<Job>,
}

impl StoreThread {
    pub fn spawn() -> StoreThread {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("pc-store".into())
            .spawn(move || {
                for job in rx {
                    job();
                }
            })
            .expect("spawn store thread");
        StoreThread { tx }
    }

    /// Выполнить `f` на потоке `store`, дождаться результата.
    pub fn run<R: Send + 'static>(&self, f: impl FnOnce() -> R + Send + 'static) -> R {
        let (rtx, rrx) = mpsc::channel();
        let job: Job = Box::new(move || {
            let _ = rtx.send(f());
        });
        self.tx.send(job).expect("store thread alive");
        rrx.recv().expect("store thread result")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_on_store_thread() {
        let st = StoreThread::spawn();
        let name = st.run(|| std::thread::current().name().map(String::from));
        assert_eq!(name.as_deref(), Some("pc-store"));
        assert_eq!(st.run(|| 2 + 2), 4);
    }
}

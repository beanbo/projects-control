//! Хранилище состояния: `Repository<T>` на потоке `store`, `settings.json`, `seen-events.json`.

pub mod edits;
pub mod repo;
pub mod seen;
pub mod settings;
pub mod thread;

pub use repo::{RepoConfig, RepoNotice, Repository};
pub use thread::StoreThread;

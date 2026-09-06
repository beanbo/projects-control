//! Файловый транспорт — заглушка шага 1 (полная реализация — шаг 2, §3.4). Все секции `Unsupported`.

use std::path::PathBuf;

use async_trait::async_trait;

use pc_contract::raw::RawStatus;

use super::{AgentTransport, Cx, ErrKind, TResult, TransportError};
use crate::view::Caps;

pub struct FileTransport {
    dir: Option<PathBuf>,
}

impl FileTransport {
    pub fn new(dir: Option<PathBuf>) -> FileTransport {
        FileTransport { dir }
    }
}

#[async_trait]
impl AgentTransport for FileTransport {
    fn kind(&self) -> &'static str {
        "file"
    }
    fn describe(&self) -> String {
        self.dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "%LOCALAPPDATA%\\ProjectsControl\\agents\\<id>".into())
    }
    fn caps(&self) -> Caps {
        Caps { put_var: false, reveal: false }
    }
    async fn status(&self, _cx: Cx) -> TResult<RawStatus> {
        Err(TransportError::new(ErrKind::Unsupported, "файловый транспорт — шаг 2"))
    }
}

//! Транспорты (§3.4): Strategy-трейт `AgentTransport`, контекст `Cx`, фабрика `build`.
//! Шаг 1 — HTTP `status`/`events`; остальные методы по умолчанию `Unsupported` (реализуются на шаге 2).

pub mod none;
pub mod http;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use secrecy::SecretString;

use pc_contract::raw::{RawAction, RawActiveJob, RawData, RawEvent, RawJob, RawLogTail, RawPutResult, RawStatus, RawVar};

use crate::config::ModuleConfig;
use crate::pools::Lane;
use crate::view::{Caps, Compat};

#[derive(Clone)]
pub struct Cx {
    pub timeout: Duration,
    pub cancel: CancellationToken,
    pub lane: Lane,
}

impl Cx {
    pub fn new(timeout: Duration, cancel: CancellationToken, lane: Lane) -> Cx {
        Cx { timeout, cancel, lane }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrKind {
    Connect,
    Timeout,
    Busy,
    Http,
    Decode,
    Unsupported,
    Io,
    Auth,
    NotFound,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct TransportError {
    pub kind: ErrKind,
    pub msg: String,
    pub http_status: Option<u16>,
    pub retryable: bool,
}

impl TransportError {
    pub fn new(kind: ErrKind, msg: impl Into<String>) -> TransportError {
        TransportError { kind, msg: msg.into(), http_status: None, retryable: matches!(kind, ErrKind::Http | ErrKind::Connect | ErrKind::Timeout) }
    }
    /// Неудача статуса, засчитываемая breaker'ом (обрыв связи).
    pub fn breaks(&self) -> bool {
        matches!(self.kind, ErrKind::Connect | ErrKind::Timeout | ErrKind::Http | ErrKind::Decode | ErrKind::Auth | ErrKind::Io)
    }
}

pub type TResult<T> = Result<T, TransportError>;

#[async_trait]
pub trait AgentTransport: Send + Sync + 'static {
    fn kind(&self) -> &'static str;
    fn describe(&self) -> String;
    fn caps(&self) -> Caps;
    fn compat(&self) -> Compat {
        Compat::Same
    }
    async fn status(&self, cx: Cx) -> TResult<RawStatus>;
    async fn events(&self, _cx: Cx, _since: Option<String>, _limit: u32) -> TResult<Vec<RawEvent>> {
        Err(TransportError::new(ErrKind::Unsupported, "events не поддержан"))
    }
    async fn vars(&self, _cx: Cx) -> TResult<Vec<RawVar>> {
        Err(TransportError::new(ErrKind::Unsupported, "vars не поддержан"))
    }
    async fn actions(&self, _cx: Cx) -> TResult<Vec<RawAction>> {
        Err(TransportError::new(ErrKind::Unsupported, "actions не поддержан"))
    }
    async fn data(&self, _cx: Cx) -> TResult<RawData> {
        Err(TransportError::new(ErrKind::Unsupported, "data не поддержан"))
    }
    async fn log_tail(&self, _cx: Cx, _file: &str, _before: Option<u64>) -> TResult<RawLogTail> {
        Err(TransportError::new(ErrKind::Unsupported, "log не поддержан"))
    }
    /// PUT переменной. `Unsupported`, если `!caps.put_var`.
    async fn put_var(&self, _cx: Cx, _name: &str, _value: &str) -> TResult<RawPutResult> {
        Err(TransportError::new(ErrKind::Unsupported, "put_var не поддержан"))
    }
    /// Одноразовый reveal секрета. `Unsupported`, если `!caps.reveal`.
    async fn reveal(&self, _cx: Cx, _name: &str) -> TResult<SecretString> {
        Err(TransportError::new(ErrKind::Unsupported, "reveal не поддержан"))
    }
    async fn run_action(&self, _cx: Cx, _id: &str, _timeout_sec: u32) -> TResult<String> {
        Err(TransportError::new(ErrKind::Unsupported, "run_action не поддержан"))
    }
    async fn job(&self, _cx: Cx, _job: &str) -> TResult<RawJob> {
        Err(TransportError::new(ErrKind::Unsupported, "job не поддержан"))
    }
    /// Опциональный список активных job `GET /jobs` (C13).
    async fn jobs(&self, _cx: Cx) -> TResult<Vec<RawActiveJob>> {
        Err(TransportError::new(ErrKind::Unsupported, "jobs не поддержан"))
    }
}

/// Фабрика по `transport.kind` (v1.0: HTTP loopback и `none` для модулей в планах).
pub fn build(cfg: &ModuleConfig, client: reqwest::Client) -> Arc<dyn AgentTransport> {
    use pc_contract::manifest::Transport;
    match &cfg.manifest.transport {
        Transport::Http { url, .. } => Arc::new(http::HttpTransport::new(url.clone(), client, cfg.auth, cfg.token.clone())),
        Transport::None => Arc::new(none::NoTransport),
    }
}

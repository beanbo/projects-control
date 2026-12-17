//! HTTP-транспорт (§3.4). `reqwest` без TLS и без прокси (`no_proxy` обязательно — иначе 127.0.0.1 уйдёт в прокси Claude).

use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;

use pc_contract::raw::{RawAction, RawActiveJob, RawData, RawEvent, RawJob, RawLogTail, RawPutResult, RawStatus, RawVar};

use super::{AgentTransport, Cx, ErrKind, TResult, TransportError};
use crate::pools::MAX_IDLE_PER_HOST;
use crate::view::{Caps, Compat};

const SEG: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// Один клиент на ядро (§3.4).
pub fn client() -> Client {
    Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_millis(500))
        .pool_max_idle_per_host(MAX_IDLE_PER_HOST)
        .pool_idle_timeout(std::time::Duration::from_secs(90))
        .tcp_nodelay(true)
        .build()
        .expect("reqwest client")
}

pub struct HttpTransport {
    base: String,
    client: Client,
    auth: bool,
    token: Option<SecretString>,
    last_contract: AtomicU32,
}

fn enc(s: &str) -> String {
    utf8_percent_encode(s, SEG).to_string()
}

impl HttpTransport {
    pub fn new(base: String, client: Client, auth: bool, token: Option<SecretString>) -> HttpTransport {
        HttpTransport { base: base.trim_end_matches('/').to_string(), client, auth, token, last_contract: AtomicU32::new(1) }
    }

    fn u(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    fn auth(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.auth {
            if let Some(t) = &self.token {
                return rb.header("X-PC-Token", t.expose_secret());
            }
        }
        rb
    }

    /// Отправить запрос: отмена по cancel, чтение тела (≤ 1 МБ), возврат (код, байты). Коды не трактуются.
    async fn send(&self, cx: &Cx, rb: reqwest::RequestBuilder) -> TResult<(u16, Vec<u8>)> {
        let resp = tokio::select! {
            _ = cx.cancel.cancelled() => return Err(TransportError::new(ErrKind::Cancelled, "отменено")),
            r = rb.send() => r.map_err(|e| classify(&e))?,
        };
        let status = resp.status();
        if let Some(v) = resp.headers().get("x-pc-contract").and_then(|h| h.to_str().ok()).and_then(|s| s.trim().parse::<u32>().ok()) {
            self.last_contract.store(v, Ordering::Relaxed);
        }
        let bytes = resp.bytes().await.map_err(|e| classify(&e))?;
        if bytes.len() > 1_048_576 {
            return Err(TransportError::new(ErrKind::Decode, "тело > 1 МБ"));
        }
        Ok((status.as_u16(), bytes.to_vec()))
    }

    async fn get_json<T: DeserializeOwned>(&self, cx: &Cx, path: &str) -> TResult<T> {
        let (status, bytes) = self.send(cx, self.auth(self.client.get(self.u(path)).timeout(cx.timeout))).await?;
        match status {
            404 => return Err(TransportError { kind: ErrKind::NotFound, msg: "404".into(), http_status: Some(404), retryable: false }),
            401 | 403 => return Err(TransportError { kind: ErrKind::Auth, msg: format!("{status}"), http_status: Some(status), retryable: false }),
            s if !(200..300).contains(&s) => {
                return Err(TransportError { kind: ErrKind::Http, msg: format!("{s}"), http_status: Some(s), retryable: (500..600).contains(&s) })
            }
            _ => {}
        }
        serde_json::from_slice::<T>(&bytes).map_err(|e| TransportError { kind: ErrKind::Decode, msg: e.to_string(), http_status: Some(status), retryable: false })
    }
}

fn classify(e: &reqwest::Error) -> TransportError {
    let kind = if e.is_timeout() {
        ErrKind::Timeout
    } else if e.is_connect() {
        ErrKind::Connect
    } else if e.is_decode() {
        ErrKind::Decode
    } else {
        ErrKind::Http
    };
    // Тело в сообщение не попадает (§3.12).
    TransportError::new(kind, format!("{kind:?}"))
}

#[async_trait]
impl AgentTransport for HttpTransport {
    fn kind(&self) -> &'static str {
        "http"
    }
    fn describe(&self) -> String {
        self.base.clone()
    }
    fn caps(&self) -> Caps {
        Caps { put_var: true, reveal: true }
    }
    fn compat(&self) -> Compat {
        match self.last_contract.load(Ordering::Relaxed) {
            0 | 1 => Compat::Same,
            major => Compat::Newer { major },
        }
    }
    async fn status(&self, cx: Cx) -> TResult<RawStatus> {
        self.get_json(&cx, "status").await
    }
    async fn events(&self, cx: Cx, since: Option<String>, limit: u32) -> TResult<Vec<RawEvent>> {
        let mut path = format!("events?limit={limit}");
        if let Some(s) = since {
            path.push_str(&format!("&since={}", utf8_percent_encode(&s, SEG)));
        }
        self.get_json(&cx, &path).await
    }
    async fn vars(&self, cx: Cx) -> TResult<Vec<RawVar>> {
        self.get_json(&cx, "vars").await
    }
    async fn actions(&self, cx: Cx) -> TResult<Vec<RawAction>> {
        self.get_json(&cx, "actions").await
    }
    async fn data(&self, cx: Cx) -> TResult<RawData> {
        self.get_json(&cx, "data").await
    }
    async fn log_tail(&self, cx: Cx, file: &str, before: Option<u64>) -> TResult<RawLogTail> {
        let mut path = format!("log?file={}&bytes=65536", utf8_percent_encode(file, SEG));
        if let Some(b) = before {
            path.push_str(&format!("&before={b}"));
        }
        self.get_json(&cx, &path).await
    }

    async fn put_var(&self, cx: Cx, name: &str, value: &str) -> TResult<RawPutResult> {
        let url = self.u(&format!("vars/{}", enc(name)));
        let req = self.auth(self.client.put(url).timeout(cx.timeout)).json(&serde_json::json!({ "value": value }));
        let (status, bytes) = self.send(&cx, req).await?;
        if status == 405 {
            return Err(TransportError { kind: ErrKind::Unsupported, msg: "405".into(), http_status: Some(405), retryable: false });
        }
        // Тело PUT/vars не попадает в сообщение об ошибке (§3.12).
        serde_json::from_slice(&bytes).map_err(|_| TransportError { kind: ErrKind::Decode, msg: "put".into(), http_status: Some(status), retryable: false })
    }

    async fn reveal(&self, cx: Cx, name: &str) -> TResult<SecretString> {
        let url = self.u(&format!("vars/{}/reveal", enc(name)));
        let req = self.auth(self.client.get(url).timeout(cx.timeout));
        let (_status, bytes) = self.send(&cx, req).await?;
        #[derive(serde::Deserialize)]
        struct R {
            value: String,
        }
        // Значение немедленно в SecretString; ни тела, ни значения в лог (§3.12).
        serde_json::from_slice::<R>(&bytes)
            .map(|r| SecretString::from(r.value))
            .map_err(|_| TransportError { kind: ErrKind::Decode, msg: "reveal".into(), http_status: None, retryable: false })
    }

    async fn run_action(&self, cx: Cx, id: &str, _timeout_sec: u32) -> TResult<String> {
        let url = self.u(&format!("actions/{}", enc(id)));
        let req = self.auth(self.client.post(url).timeout(cx.timeout));
        let (_status, bytes) = self.send(&cx, req).await?;
        #[derive(serde::Deserialize)]
        struct R {
            job: String,
        }
        serde_json::from_slice::<R>(&bytes).map(|r| r.job).map_err(|e| TransportError { kind: ErrKind::Decode, msg: e.to_string(), http_status: None, retryable: false })
    }

    async fn job(&self, cx: Cx, job: &str) -> TResult<RawJob> {
        self.get_json(&cx, &format!("jobs/{}", utf8_percent_encode(job, SEG))).await
    }

    async fn jobs(&self, cx: Cx) -> TResult<Vec<RawActiveJob>> {
        self.get_json(&cx, "jobs").await
    }
}


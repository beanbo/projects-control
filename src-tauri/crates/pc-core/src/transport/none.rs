//! Транспорт «агента ещё нет»: модуль объявлен в планах (`planned: true` в манифесте).
//! Ядро такой модуль не опрашивает вовсе, поэтому сюда попасть можно только по ошибке —
//! на всякий случай все секции отвечают `Unsupported`, а не паникуют.

use async_trait::async_trait;

use pc_contract::raw::RawStatus;

use super::{AgentTransport, Cx, ErrKind, TResult, TransportError};
use crate::view::Caps;

pub struct NoTransport;

#[async_trait]
impl AgentTransport for NoTransport {
    fn kind(&self) -> &'static str {
        "none"
    }
    fn describe(&self) -> String {
        "агента ещё нет".into()
    }
    fn caps(&self) -> Caps {
        Caps { put_var: false, reveal: false }
    }
    async fn status(&self, _cx: Cx) -> TResult<RawStatus> {
        Err(TransportError::new(ErrKind::Unsupported, "модуль в планах: агента ещё нет"))
    }
}

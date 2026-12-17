//! `CoreHandle`: команды Tauri шлют сюда сообщение и ждут ответ; никакого IO в командах (§3.1).

use std::sync::Arc;

use secrecy::SecretString;
use tokio::sync::{mpsc, oneshot};

use crate::err::{CmdResult, CoreError};
use crate::ids::ModuleId;
use crate::ports::Sink;
use crate::view::{JobRef, LogTailView, PutOutcome, UiIntent};

pub enum CoreIn {
    Subscribe { sink: Arc<dyn Sink>, reply: oneshot::Sender<()> },
    UiReady { first_paint_ms: f64 },
    ViewChanged { module_id: Option<ModuleId>, tab: Option<String>, log_file: Option<String> },
    MarkRead { ids: Option<Vec<ModuleId>>, reply: oneshot::Sender<()> },
    RescanManifests { reply: oneshot::Sender<()> },
    ModuleRefresh { module_id: ModuleId },
    RefreshAll { reply: oneshot::Sender<()> },
    RunAction { module_id: ModuleId, action_id: String, confirmed: bool, reply: oneshot::Sender<CmdResult<JobRef>> },
    ApplyRestart { module_id: ModuleId, confirmed: bool, reply: oneshot::Sender<CmdResult<JobRef>> },
    ApplyReload { module_id: ModuleId, confirmed: bool, reply: oneshot::Sender<CmdResult<JobRef>> },
    PutVar { module_id: ModuleId, name: String, value: String, reply: oneshot::Sender<CmdResult<PutOutcome>> },
    Reveal { module_id: ModuleId, name: String, reply: oneshot::Sender<CmdResult<SecretString>> },
    VarCopy { module_id: ModuleId, name: String, reply: oneshot::Sender<CmdResult<()>> },
    LogTail { module_id: ModuleId, file: String, before: Option<u64>, reply: oneshot::Sender<CmdResult<LogTailView>> },
    LogPath { module_id: ModuleId, file: String, reply: oneshot::Sender<CmdResult<std::path::PathBuf>> },
    EditsDiscard { module_id: ModuleId, reply: oneshot::Sender<CmdResult<()>> },
    SettingsUpdate { patch: serde_json::Value, base: u64, reply: oneshot::Sender<CmdResult<crate::store::settings::Settings>> },
    AgentTokenSet { module_id: ModuleId, token: String, reply: oneshot::Sender<CmdResult<()>> },
    AgentTokenDelete { module_id: ModuleId, reply: oneshot::Sender<CmdResult<()>> },
    ToastActivated { intent: UiIntent },
    UiIntentAck { token: u64 },
    SetHidden(bool),
    /// Режим обслуживания (например, Игровой режим): приостановка опроса и подавление тостов + окно стабилизации.
    SetMaintenance { active: bool, grace_sec: u64 },
    Shutdown { reply: oneshot::Sender<()> },
}

#[derive(Clone)]
pub struct CoreHandle {
    tx: mpsc::Sender<CoreIn>,
}

impl CoreHandle {
    pub fn new(tx: mpsc::Sender<CoreIn>) -> CoreHandle {
        CoreHandle { tx }
    }

    async fn send(&self, msg: CoreIn) {
        let _ = self.tx.send(msg).await;
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<CmdResult<T>>) -> CoreIn) -> CmdResult<T> {
        let (reply, rx) = oneshot::channel();
        self.send(make(reply)).await;
        rx.await.unwrap_or_else(|_| Err(CoreError::new("os", "ядро не ответило")))
    }

    pub async fn subscribe(&self, sink: Arc<dyn Sink>) {
        let (reply, rx) = oneshot::channel();
        self.send(CoreIn::Subscribe { sink, reply }).await;
        let _ = rx.await;
    }

    pub async fn ui_ready(&self, first_paint_ms: f64) {
        self.send(CoreIn::UiReady { first_paint_ms }).await;
    }

    pub async fn view_changed(&self, module_id: Option<ModuleId>, tab: Option<String>, log_file: Option<String>) {
        self.send(CoreIn::ViewChanged { module_id, tab, log_file }).await;
    }

    pub async fn mark_read(&self, ids: Option<Vec<ModuleId>>) {
        let (reply, rx) = oneshot::channel();
        self.send(CoreIn::MarkRead { ids, reply }).await;
        let _ = rx.await;
    }

    pub async fn rescan(&self) {
        let (reply, rx) = oneshot::channel();
        self.send(CoreIn::RescanManifests { reply }).await;
        let _ = rx.await;
    }

    /// Внеочередной опрос всех модулей («Проверить всё сейчас» в трее). Ответ — приём команды, не конец опроса.
    pub async fn refresh_all(&self) {
        let (reply, rx) = oneshot::channel();
        self.send(CoreIn::RefreshAll { reply }).await;
        let _ = rx.await;
    }

    pub async fn module_refresh(&self, module_id: ModuleId) {
        self.send(CoreIn::ModuleRefresh { module_id }).await;
    }

    pub async fn run_action(&self, module_id: ModuleId, action_id: String, confirmed: bool) -> CmdResult<JobRef> {
        self.ask(|reply| CoreIn::RunAction { module_id, action_id, confirmed, reply }).await
    }

    pub async fn apply_restart(&self, module_id: ModuleId, confirmed: bool) -> CmdResult<JobRef> {
        self.ask(|reply| CoreIn::ApplyRestart { module_id, confirmed, reply }).await
    }

    pub async fn apply_reload(&self, module_id: ModuleId, confirmed: bool) -> CmdResult<JobRef> {
        self.ask(|reply| CoreIn::ApplyReload { module_id, confirmed, reply }).await
    }

    pub async fn put_var(&self, module_id: ModuleId, name: String, value: String) -> CmdResult<PutOutcome> {
        self.ask(|reply| CoreIn::PutVar { module_id, name, value, reply }).await
    }

    pub async fn reveal(&self, module_id: ModuleId, name: String) -> CmdResult<SecretString> {
        self.ask(|reply| CoreIn::Reveal { module_id, name, reply }).await
    }

    pub async fn var_copy(&self, module_id: ModuleId, name: String) -> CmdResult<()> {
        self.ask(|reply| CoreIn::VarCopy { module_id, name, reply }).await
    }

    pub async fn log_tail(&self, module_id: ModuleId, file: String, before: Option<u64>) -> CmdResult<LogTailView> {
        self.ask(|reply| CoreIn::LogTail { module_id, file, before, reply }).await
    }

    pub async fn log_path(&self, module_id: ModuleId, file: String) -> CmdResult<std::path::PathBuf> {
        self.ask(|reply| CoreIn::LogPath { module_id, file, reply }).await
    }

    pub async fn edits_discard(&self, module_id: ModuleId) -> CmdResult<()> {
        self.ask(|reply| CoreIn::EditsDiscard { module_id, reply }).await
    }

    pub async fn settings_update(&self, patch: serde_json::Value, base: u64) -> CmdResult<crate::store::settings::Settings> {
        self.ask(|reply| CoreIn::SettingsUpdate { patch, base, reply }).await
    }

    pub async fn agent_token_set(&self, module_id: ModuleId, token: String) -> CmdResult<()> {
        self.ask(|reply| CoreIn::AgentTokenSet { module_id, token, reply }).await
    }

    pub async fn agent_token_delete(&self, module_id: ModuleId) -> CmdResult<()> {
        self.ask(|reply| CoreIn::AgentTokenDelete { module_id, reply }).await
    }

    pub async fn toast_activated(&self, intent: UiIntent) {
        self.send(CoreIn::ToastActivated { intent }).await;
    }

    pub async fn ui_intent_ack(&self, token: u64) {
        self.send(CoreIn::UiIntentAck { token }).await;
    }

    pub async fn set_hidden(&self, hidden: bool) {
        self.send(CoreIn::SetHidden(hidden)).await;
    }

    pub async fn set_maintenance(&self, active: bool, grace_sec: u64) {
        self.send(CoreIn::SetMaintenance { active, grace_sec }).await;
    }

    pub async fn shutdown(&self) {
        let (reply, rx) = oneshot::channel();
        self.send(CoreIn::Shutdown { reply }).await;
        let _ = rx.await;
    }
}

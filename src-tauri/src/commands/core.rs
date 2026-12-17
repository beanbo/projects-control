//! Базовые команды шага 1: подписка на поток, готовность UI, смена вкладки, рескан, обновление, «Прочитано».

use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use pc_core::ModuleId;

use crate::app_state::AppState;
use crate::bridge::{ChannelSink, Wire};

#[tauri::command]
pub async fn core_subscribe(state: State<'_, AppState>, channel: Channel<Wire>) -> Result<(), String> {
    let handle = state.core.handle.clone();
    let sink = Arc::new(ChannelSink::new(channel));
    handle.subscribe(sink).await;
    Ok(())
}

#[tauri::command]
pub async fn ui_ready(app: tauri::AppHandle, state: State<'_, AppState>, first_paint_ms: f64) -> Result<(), String> {
    state.core.handle.clone().ui_ready(first_paint_ms).await;
    crate::app::flush_pending_nav(&app);
    Ok(())
}

#[tauri::command]
pub async fn ui_view_changed(
    state: State<'_, AppState>,
    module_id: Option<String>,
    tab: Option<String>,
    log_file: Option<String>,
) -> Result<(), String> {
    state.core.handle.clone().view_changed(module_id.map(ModuleId::new), tab, log_file).await;
    Ok(())
}

#[tauri::command]
pub async fn manifests_rescan(state: State<'_, AppState>) -> Result<(), String> {
    state.core.handle.clone().rescan().await;
    Ok(())
}

#[tauri::command]
pub async fn module_refresh(state: State<'_, AppState>, module_id: String, _section: Option<String>) -> Result<(), String> {
    state.core.handle.clone().module_refresh(ModuleId::new(module_id)).await;
    Ok(())
}

#[tauri::command]
pub async fn refresh_all(state: State<'_, AppState>) -> Result<(), String> {
    state.core.handle.clone().refresh_all().await;
    Ok(())
}

#[tauri::command]
pub async fn notif_mark_read(state: State<'_, AppState>, module_ids: Option<Vec<String>>) -> Result<(), String> {
    let ids = module_ids.map(|v| v.into_iter().map(ModuleId::new).collect());
    state.core.handle.clone().mark_read(ids).await;
    Ok(())
}

#[tauri::command]
pub async fn ui_intent_ack(state: State<'_, AppState>, token: u64) -> Result<(), String> {
    state.core.handle.clone().ui_intent_ack(token).await;
    Ok(())
}

#[tauri::command]
pub async fn app_quit(app: tauri::AppHandle) -> Result<(), String> {
    crate::app::quit(&app);
    Ok(())
}

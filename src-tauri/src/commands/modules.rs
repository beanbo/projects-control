//! Команды страницы модуля (шаг 2): лог, действия, переменные, метки правок.

use secrecy::ExposeSecret;
use serde::Serialize;
use tauri::State;

use pc_core::err::CoreError;
use pc_core::view::{JobRef, LogTailView, PutOutcome};
use pc_core::ModuleId;

use crate::app_state::AppState;

/// Ошибка команды в UI: `code` — для логики, `text` — фраза для баннера (приложение B).
#[derive(Serialize)]
pub struct CommandError {
    pub code: String,
    pub text: String,
}

impl From<CoreError> for CommandError {
    fn from(e: CoreError) -> Self {
        CommandError { code: e.code, text: e.text }
    }
}

type R<T> = Result<T, CommandError>;

#[tauri::command]
pub async fn log_tail(state: State<'_, AppState>, module_id: String, file: String, before: Option<u64>) -> R<LogTailView> {
    Ok(state.core.handle.clone().log_tail(ModuleId::new(module_id), file, before).await?)
}

/// Открыть локальный файл лога в проводнике Windows (`explorer.exe /select`).
#[tauri::command]
pub async fn log_open_in_explorer(state: State<'_, AppState>, module_id: String, file: String) -> R<()> {
    let path = state.core.handle.clone().log_path(ModuleId::new(module_id), file).await?;
    let mut cmd = std::process::Command::new("explorer.exe");
    if path.is_file() {
        cmd.arg(format!("/select,{}", path.display()));
    } else if let Some(parent) = path.parent().filter(|p| p.is_dir()) {
        cmd.arg(parent);
    } else {
        return Err(CommandError {
            code: "not_found".into(),
            text: format!("файл лога не найден: {}", path.display()),
        });
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| CommandError { code: "os".into(), text: format!("не удалось открыть проводник: {e}") })
}

#[tauri::command]
pub async fn action_run(state: State<'_, AppState>, module_id: String, action_id: String, confirmed: bool) -> R<JobRef> {
    Ok(state.core.handle.clone().run_action(ModuleId::new(module_id), action_id, confirmed).await?)
}

#[tauri::command]
pub async fn edits_apply_restart(state: State<'_, AppState>, module_id: String, confirmed: bool) -> R<JobRef> {
    Ok(state.core.handle.clone().apply_restart(ModuleId::new(module_id), confirmed).await?)
}

#[tauri::command]
pub async fn edits_apply_reload(state: State<'_, AppState>, module_id: String, confirmed: bool) -> R<JobRef> {
    Ok(state.core.handle.clone().apply_reload(ModuleId::new(module_id), confirmed).await?)
}

#[tauri::command]
pub async fn var_put(state: State<'_, AppState>, module_id: String, name: String, value: String) -> R<PutOutcome> {
    Ok(state.core.handle.clone().put_var(ModuleId::new(module_id), name, value).await?)
}

#[derive(Serialize)]
pub struct Revealed {
    pub value: String,
}

#[tauri::command]
pub async fn var_reveal(state: State<'_, AppState>, module_id: String, name: String) -> R<Revealed> {
    let secret = state.core.handle.clone().reveal(ModuleId::new(module_id), name).await?;
    // Единственное место, где значение секрета пересекает границу в UI (одноразовый ответ, §3.8).
    Ok(Revealed { value: secret.expose_secret().to_string() })
}

#[tauri::command]
pub async fn var_copy(state: State<'_, AppState>, module_id: String, name: String) -> R<()> {
    Ok(state.core.handle.clone().var_copy(ModuleId::new(module_id), name).await?)
}

#[tauri::command]
pub async fn edits_discard(state: State<'_, AppState>, module_id: String) -> R<()> {
    Ok(state.core.handle.clone().edits_discard(ModuleId::new(module_id)).await?)
}

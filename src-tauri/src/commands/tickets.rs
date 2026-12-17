//! Команды фичи тикетов (шаг 5, приложение B). Вся семантика — в `pc_tickets`.

use std::path::PathBuf;

use tauri::State;

use pc_core::ModuleId;
use pc_tickets::{HandoffResult, HtmlSource, Prompts, RunRef, TicketError, TicketFull, TicketRow};

use crate::app_state::AppState;
use crate::commands::modules::CommandError;

impl From<TicketError> for CommandError {
    fn from(e: TicketError) -> Self {
        CommandError { code: e.code().into(), text: e.text() }
    }
}

type R<T> = Result<T, CommandError>;

fn mid(s: String) -> ModuleId {
    ModuleId::new(s)
}

#[tauri::command]
pub async fn tickets_list(state: State<'_, AppState>, module_id: String) -> R<Vec<TicketRow>> {
    Ok(state.tickets.list(&mid(module_id))?)
}

#[tauri::command]
pub async fn tickets_get(state: State<'_, AppState>, module_id: String, id: String) -> R<TicketFull> {
    Ok(state.tickets.get(&mid(module_id), &id)?)
}

#[tauri::command]
pub async fn tickets_set_local(state: State<'_, AppState>, module_id: String, id: String, patch: serde_json::Value) -> R<()> {
    Ok(state.tickets.set_local(&mid(module_id), &id, patch)?)
}

#[tauri::command]
pub async fn tickets_prompts(state: State<'_, AppState>, module_id: String) -> R<Prompts> {
    Ok(state.tickets.prompts(&mid(module_id))?)
}

#[tauri::command]
pub async fn tickets_prompt_preview(state: State<'_, AppState>, module_id: String, id: String, preset: Option<String>, free: String) -> R<String> {
    Ok(state.tickets.prompt_preview(&mid(module_id), &id, preset.as_deref(), &free)?)
}

#[tauri::command]
pub async fn tickets_import_html(state: State<'_, AppState>, module_id: String, path: Option<String>, text: Option<String>) -> R<TicketRow> {
    let (source, hint) = match (path, text) {
        (Some(p), _) => {
            let pb = PathBuf::from(&p);
            let hint = pb.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            (HtmlSource::Path(pb), hint)
        }
        (None, Some(t)) => (HtmlSource::Text(t), String::new()),
        (None, None) => return Err(CommandError { code: "invalid".into(), text: "укажите путь к сохранённой странице".into() }),
    };
    Ok(state.tickets.import_html(&mid(module_id), source, &hint)?)
}

#[tauri::command]
pub async fn tickets_handoff_gui(state: State<'_, AppState>, module_id: String, id: String, label: String, prompt: String) -> R<HandoffResult> {
    Ok(state.tickets.handoff_gui(&mid(module_id), &id, &label, &prompt)?)
}

#[tauri::command]
pub async fn tickets_run_cli(state: State<'_, AppState>, module_id: String, id: String, label: String, preset: Option<String>, free: String, full_access: bool) -> R<RunRef> {
    Ok(state.tickets.run_cli(&mid(module_id), &id, &label, preset.as_deref(), &free, full_access).await?)
}

#[tauri::command]
pub async fn tickets_cancel_cli(state: State<'_, AppState>, module_id: String, id: String) -> R<()> {
    Ok(state.tickets.cancel_cli(&mid(module_id), &id)?)
}

#[tauri::command]
pub async fn tickets_open_path(state: State<'_, AppState>, module_id: String, rel: String) -> R<()> {
    Ok(state.tickets.open_path(&mid(module_id), &rel)?)
}

#[tauri::command]
pub async fn tickets_open_attachment(state: State<'_, AppState>, module_id: String, id: String, index: usize) -> R<()> {
    Ok(state.tickets.open_attachment(&mid(module_id), &id, index)?)
}

//! Команды экрана настроек (шаг 4): настройки, токен, автозапуск, «Показать пример».

use tauri::State;

use pc_core::store::settings::Settings;
use pc_core::ModuleId;

use crate::app_state::AppState;
use crate::commands::modules::CommandError;
use crate::profile;

type R<T> = Result<T, CommandError>;

#[tauri::command]
pub async fn settings_update(app: tauri::AppHandle, state: State<'_, AppState>, patch: serde_json::Value, base: u64) -> R<Settings> {
    let s = state.core.handle.clone().settings_update(patch, base).await?;
    crate::app::set_minimize_to_tray(s.general.minimize_to_tray);
    crate::app::set_unload_webview(s.general.unload_webview_in_tray);
    crate::os::updater::set_auto_check(&app, s.general.auto_check_updates);
    crate::os::tray::sync_dnd(&app, &s.toasts);
    // Пробросить настройки фичи тикетов в сервис.
    if let Some(t) = s.features.get("tickets").cloned() {
        if let Ok(ts) = serde_json::from_value(t) {
            state.tickets.set_settings(ts);
        }
    }
    Ok(s)
}

#[tauri::command]
pub async fn agent_token_set(state: State<'_, AppState>, module_id: String, token: String) -> R<()> {
    Ok(state.core.handle.clone().agent_token_set(ModuleId::new(module_id), token).await?)
}

/// Источник правды автозапуска — планировщик (§3.13).
#[tauri::command]
pub async fn autostart_query() -> R<bool> {
    let id = profile::identity();
    match crate::os::autostart::query(id) {
        Ok(Some(info)) => Ok(info.enabled),
        Ok(None) => Ok(false),
        Err(e) => Err(CommandError { code: "os".into(), text: e }),
    }
}

#[tauri::command]
pub async fn autostart_set(enabled: bool) -> R<()> {
    let id = profile::identity();
    let exe = std::env::current_exe().map_err(|e| CommandError { code: "os".into(), text: e.to_string() })?;
    let r = if enabled { crate::os::autostart::enable(id, &exe) } else { crate::os::autostart::disable(id) };
    r.map_err(|e| CommandError { code: "os".into(), text: e })
}

/// «Показать пример»: тост данными худшего модуля и его последним событием (§3.10).
#[tauri::command]
pub async fn toast_example(state: State<'_, AppState>) -> R<()> {
    use pc_core::view::ModuleView;
    let modules = state.core.store.snapshot();
    let worst: Option<&ModuleView> = modules
        .iter()
        .filter(|m| m.status.is_some())
        .min_by_key(|m| m.status.as_ref().map(|s| s.status.rank()).unwrap_or(9));
    let id = profile::identity();
    let icon = id.state_dir().join("icon.png");
    let icon_uri = format!("file:///{}", icon.to_string_lossy().replace('\\', "/"));
    let (title, body) = match worst {
        Some(m) => {
            let st = m.status.as_ref().unwrap();
            let last = m.events.first();
            let body = match last {
                Some(e) => {
                    let hm = chrono::DateTime::parse_from_rfc3339(&e.ts).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
                    if hm.is_empty() { e.text.clone() } else { format!("{hm} · {}", e.text) }
                }
                None => st.status_detail.clone(),
            };
            (format!("{} — {}", m.manifest.name, st.status_text.to_lowercase()), body)
        }
        None => (crate::texts::TOAST_EXAMPLE_TITLE.to_string(), crate::texts::TOAST_EXAMPLE_BODY.to_string()),
    };
    let xml = crate::os::toast_xml::build(&crate::os::toast_xml::ToastSpec {
        title: &title,
        body: &body,
        module_id: "example",
        toast_id: &format!("ex{}", chrono::Utc::now().timestamp_millis()),
        primary: None,
        sound: false,
        icon: Some(&icon_uri),
    });
    crate::os::toast::show(id.aumid, &xml, crate::app::on_toast_activated).map_err(|_| CommandError {
        code: "os".into(),
        text: "Windows не показал уведомление: Параметры → Уведомления → Projects control".into(),
    })
}

#[tauri::command]
pub async fn agent_dir_fix_acl(_state: State<'_, AppState>, _module_id: String) -> R<()> {
    Err(CommandError { code: "unsupported".into(), text: "файловый транспорт будет добавлен отдельно".into() })
}

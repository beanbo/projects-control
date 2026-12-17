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

#[tauri::command]
pub async fn agent_token_delete(state: State<'_, AppState>, module_id: String) -> R<()> {
    Ok(state.core.handle.clone().agent_token_delete(ModuleId::new(module_id)).await?)
}

/// Открыть папку логов приложения в проводнике Windows.
#[tauri::command]
pub async fn open_logs_dir() -> R<()> {
    let dir = profile::identity().log_dir();
    let _ = std::fs::create_dir_all(&dir);
    std::process::Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| CommandError { code: "os".into(), text: format!("не удалось открыть папку логов: {e}") })
}

/// Санитизированная диагностическая сводка пульта (без токенов, секретов и значений переменных).
#[tauri::command]
pub async fn diagnostics_summary(app: tauri::AppHandle, state: State<'_, AppState>) -> R<String> {
    let id = profile::identity();
    let ver = env!("CARGO_PKG_VERSION");
    let prof = if id.is_dev() { "dev" } else { "release" };
    let autostart = crate::os::autostart::query(id).ok().flatten().map(|i| i.enabled).unwrap_or(false);
    let game = crate::os::game_mode::status(&app)
        .map(|(p, m)| format!("{p:?} ({m:?})"))
        .unwrap_or_else(|| "недоступен".into());
    let modules = state.core.store.snapshot();
    let mut lines = vec![
        format!("Projects control v{ver} ({prof})"),
        format!("Каталог состояния: {}", id.state_dir().display()),
        format!("Каталог логов: {}", id.log_dir().display()),
        format!("Автозапуск: {}", if autostart { "вкл" } else { "выкл" }),
        format!("Игровой режим: {game}"),
        format!("Модулей: {}", modules.len()),
        String::new(),
    ];
    let mut sorted = modules;
    sorted.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    for m in sorted {
        let st = m.status.as_ref().map(|s| s.status.as_str()).unwrap_or("none");
        let lat = m.transport.latency_ms.map(|ms| format!("{ms} мс")).unwrap_or_else(|| "—".into());
        let lint_total: u32 = m.transport.lints.iter().chain(m.manifest.lints.iter()).map(|l| l.count).sum();
        let err_tail = m
            .transport
            .last_error
            .as_deref()
            .map(|e| format!(" · ошибка: {e}"))
            .unwrap_or_default();
        lines.push(format!(
            "- {} [{}] · статус={} · транспорт={:?} · задержка={} · замеч.={} · рестартов_актора={}{}",
            m.id.as_str(),
            m.transport.kind,
            st,
            m.transport.state,
            lat,
            lint_total,
            m.transport.restarts,
            err_tail,
        ));
    }
    Ok(lines.join("\n"))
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

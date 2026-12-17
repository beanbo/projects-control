//! Сборка приложения Tauri: окно с `data_directory` по профилю (D-9), single-instance по `identifier` (D-10),
//! регистрация AUMID/CLSID/ярлыка своего профиля, COM-активатор тостов, трей, закрытие в трей, завершение сеанса.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use pc_core::view::UiIntent;
use pc_core::ModuleId;

use crate::app_state::AppState;
use crate::os::{aumid, game_mode, session, toast, toast_activator, toast_xml, tray, updater};
use crate::profile::Identity;
use crate::Args;

static APP: OnceLock<AppHandle> = OnceLock::new();
static PENDING_ACTIVATION: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PENDING_NAV: Mutex<Option<String>> = Mutex::new(None);
static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(true);
static UNLOAD_WEBVIEW: AtomicBool = AtomicBool::new(true);
static HIDE_GEN: AtomicU64 = AtomicU64::new(0);

/// Через сколько секунд простоя в трее выгружать WebView2 (экономия ~330 МБ ОЗУ).
const WEBVIEW_UNLOAD_DELAY_SECS: u64 = 300;

const ICON_PNG: &[u8] = include_bytes!("../icons/128x128.png");

pub fn show_main(app: &AppHandle) {
    // Только с потоков оболочки (меню и значок трея, второй экземпляр, активатор тостов): здесь
    // синхронное ожидание ядра. Из задач ядра звать нельзя, для них есть `show_window_only`.
    show_window_only(app);
    if let Some(st) = app.try_state::<AppState>() {
        st.core.block_on(st.core.handle.set_hidden(false));
    }
}

/// Только окно, без обращения к ядру: безопасно звать откуда угодно, в том числе из задач ядра.
/// Если WebView2 был выгружен в трее — пересоздаём его на главном потоке.
pub fn show_window_only(app: &AppHandle) {
    HIDE_GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Ok(w) = create_main_window(&handle, crate::profile::identity(), true) {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    });
}

/// Открыть окно на конкретном маршруте (из меню трея), даже если WebView2 сейчас выгружен.
pub fn open_route(app: &AppHandle, route: &str) {
    if app.get_webview_window("main").is_some() {
        show_main(app);
        let _ = app.emit("pc:navigate", route);
    } else {
        if let Ok(mut g) = PENDING_NAV.lock() {
            *g = Some(route.to_string());
        }
        show_main(app);
    }
}

/// Отправить отложенный переход из трея, когда пересозданный WebView отчитался о готовности.
pub fn flush_pending_nav(app: &AppHandle) {
    let route = PENDING_NAV.lock().ok().and_then(|mut g| g.take());
    if let Some(r) = route {
        let _ = app.emit("pc:navigate", r);
    }
}

/// Хендл приложения для ОС-адаптера ядра.
pub fn app_handle() -> Option<AppHandle> {
    APP.get().cloned()
}

/// Обновить признак «сворачивать в трей» (из настроек).
pub fn set_minimize_to_tray(v: bool) {
    MINIMIZE_TO_TRAY.store(v, Ordering::SeqCst);
}

/// Обновить признак выгрузки WebView2 в трее (из настроек).
pub fn set_unload_webview(v: bool) {
    UNLOAD_WEBVIEW.store(v, Ordering::SeqCst);
    if !v {
        HIDE_GEN.fetch_add(1, Ordering::SeqCst);
    }
}

/// Выход из приложения (меню трея, завершение сеанса) → graceful через `RunEvent::ExitRequested`.
pub fn quit(app: &AppHandle) {
    if !SHUT_DOWN.load(Ordering::SeqCst) && game_mode::restore_before_quit(app) {
        return;
    }
    app.exit(0);
}

static SHUT_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Остановить ядро и дописать журнал синхронно и один раз. Зовётся из `WM_ENDSESSION`: Windows вправе
/// убить процесс сразу после ответа на него, так что ждать `ExitRequested` нельзя. И из `ExitRequested`
/// при обычном выходе. Только с потоков оболочки: внутри синхронное ожидание ядра.
pub fn shutdown_now(app: &AppHandle) {
    if SHUT_DOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(st) = app.try_state::<AppState>() {
        st.core.block_on(st.core.handle.shutdown());
    }
    tracing::info!("session.end");
    crate::logging::flush();
}

fn to_intent(a: toast_xml::ToastArgs) -> UiIntent {
    match a {
        toast_xml::ToastArgs::Open { module_id, .. } => UiIntent::OpenModule { id: ModuleId::new(module_id), tab: "events".into() },
        toast_xml::ToastArgs::Act { module_id, action_id, .. } => UiIntent::ConfirmAction { id: ModuleId::new(module_id), action_id },
    }
}

/// Активация тоста (оба пути §3.10): показать окно и передать интент ядру → UI откроет диалог.
pub fn on_toast_activated(args: String) {
    tracing::info!(args = %args, "toast.activated");
    let intent = toast_xml::parse_args(&args).map(to_intent);
    match APP.get() {
        Some(app) => {
            show_main(app);
            if let (Some(intent), Some(st)) = (intent, app.try_state::<AppState>()) {
                st.core.block_on(st.core.handle.toast_activated(intent));
            }
        }
        None => {
            PENDING_ACTIVATION.lock().map(|mut v| v.push(args)).unwrap_or(());
        }
    }
}

fn spike_toast(id: &Identity, icon: &std::path::Path) {
    let tid = uuid::Uuid::new_v4().to_string();
    let icon_uri = format!("file:///{}", icon.to_string_lossy().replace('\\', "/"));
    let xml = toast_xml::build(&toast_xml::ToastSpec {
        title: &format!("{} — спайк", id.display_name),
        body: "12:40 · Агент не отвечает & <проверка>",
        module_id: "spike",
        toast_id: &tid,
        primary: Some(("Перезапустить", "restart")),
        sound: false,
        icon: Some(&icon_uri),
    });
    let aumid = id.aumid;
    std::thread::spawn(move || {
        let _ = toast::show(aumid, &xml, on_toast_activated);
    });
}

fn read_tickets_settings(id: &Identity) -> pc_tickets::TicketsSettings {
    std::fs::read_to_string(id.state_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("features").and_then(|f| f.get("tickets")).cloned())
        .and_then(|t| serde_json::from_value(t).ok())
        .unwrap_or_default()
}

fn read_min_tray(id: &Identity) -> bool {
    std::fs::read_to_string(id.state_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("general").and_then(|g| g.get("minimize_to_tray")).and_then(|b| b.as_bool()))
        .unwrap_or(true)
}

fn read_unload_webview(id: &Identity) -> bool {
    std::fs::read_to_string(id.state_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("general").and_then(|g| g.get("unload_webview_in_tray")).and_then(|b| b.as_bool()))
        .unwrap_or(true)
}

fn read_auto_check_updates(id: &Identity) -> bool {
    std::fs::read_to_string(id.state_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("general").and_then(|g| g.get("auto_check_updates")).and_then(|b| b.as_bool()))
        .unwrap_or(true)
}

/// Права переднего плана для всплытия окна из второго экземпляра / трея (§3.13).
fn allow_foreground() {
    #[allow(non_snake_case)]
    const ASFW_ANY: u32 = 0xFFFF_FFFF;
    // SAFETY: безвредный вызов; неудача игнорируется.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Создать главное окно с повторами при кратковременной занятости WebView2 (`0x800700AA`).
pub fn create_main_window(app: &AppHandle, id: &Identity, visible: bool) -> tauri::Result<tauri::WebviewWindow> {
    if let Some(existing) = app.get_webview_window("main") {
        return Ok(existing);
    }
    let delays_ms = [250u64, 600, 1200];
    let mut last_err = None;
    for attempt in 0..=delays_ms.len() {
        match WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
            .title(id.display_name)
            .inner_size(1440.0, 900.0)
            .min_inner_size(1100.0, 700.0)
            .center()
            .decorations(false)
            .shadow(true)
            .background_color(tauri::window::Color(14, 16, 19, 255))
            .visible(visible)
            .data_directory(id.webview_dir())
            .build()
        {
            Ok(win) => {
                tracing::info!(attempt, visible, webview_dir = %id.webview_dir().display(), "startup.window_shown");
                return Ok(win);
            }
            Err(e) => {
                tracing::warn!(attempt, err = %e, "startup.window_retry");
                last_err = Some(e);
                if let Some(&delay) = delays_ms.get(attempt) {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
            }
        }
    }
    let err = last_err.expect("at least one attempt");
    tracing::error!(err = %err, "startup.window_failed");
    Err(err)
}

pub fn run(id: &'static Identity, args: Args) -> i32 {
    allow_foreground();
    let icon_for_second = id.state_dir().join("icon.png");
    let want_spike_toast = args.spike.as_deref() == Some("toast");
    let autostart = args.autostart;
    let toast_activated = args.toast_activated;

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(move |app, argv, _cwd| {
            tracing::info!(argv = ?argv, "startup.second_instance");
            show_main(app);
            if argv.windows(2).any(|w| w[0] == "--spike" && w[1] == "toast") {
                spike_toast(id, &icon_for_second);
            }
        }))
        .setup(move |app| {
            // Всё состояние, регистрация AUMID/COM и запуск ядра выполняются ПОСЛЕ проверки
            // single_instance: второй экземпляр завершается до setup и не трогает файлы профиля.
            // D-1: сначала задаём AUMID процесса и регистрируем COM-активатор тостов, чтобы
            // холодный запуск из Центра уведомлений (`--toast-activated`) без задержки принимал вызов.
            if let Err(e) = aumid::set_process_aumid(id.aumid) {
                tracing::warn!(err = %e, "startup.aumid_process_error");
            }
            match toast_activator::start(id.activator_clsid, on_toast_activated) {
                Ok(()) => tracing::info!(clsid = id.activator_clsid, toast_activated, "startup.activator_registered"),
                Err(e) => tracing::warn!(err = %e, "startup.activator_error"),
            }
            let exe = std::env::current_exe().unwrap_or_default();
            let _ = std::fs::create_dir_all(id.state_dir());
            let icon = id.state_dir().join("icon.png");
            if std::fs::read(&icon).map(|cur| cur != ICON_PNG).unwrap_or(true) {
                let _ = std::fs::write(&icon, ICON_PNG);
            }
            match aumid::register(id, &exe, &icon) {
                Ok(()) => tracing::info!(aumid = id.aumid, "startup.aumid_registered"),
                Err(e) => tracing::warn!(err = %e, "startup.aumid_error"),
            }
            match aumid::ensure_shortcut(id, &exe) {
                Ok(p) => tracing::info!(path = %p.display(), "startup.shortcut"),
                Err(e) => tracing::warn!(err = %e, "startup.shortcut_error"),
            }
            MINIMIZE_TO_TRAY.store(read_min_tray(id), Ordering::SeqCst);
            UNLOAD_WEBVIEW.store(read_unload_webview(id), Ordering::SeqCst);
            let start_hidden = autostart && !toast_activated && MINIMIZE_TO_TRAY.load(Ordering::SeqCst);

            let os = std::sync::Arc::new(crate::bridge::OsAdapter);
            let sink = pc_core::ports::SinkHolder::new();
            let tickets = pc_tickets::TicketsService::new(sink.clone(), os.clone(), read_tickets_settings(id));
            let core = pc_core::start(id.state_dir(), os, sink, vec![tickets.clone()]);
            app.manage(crate::app_state::AppState { core, tickets });
            app.manage(game_mode::GameMode::new(id));
            app.manage(updater::Updater::new(id, read_auto_check_updates(id)));

            // Лёгкое скрытое нативное окно без WebView2: держит цикл событий живым при выгрузке
            // главного окна, принимает WM_ENDSESSION и служит родителем контекстного меню трея.
            let host = tauri::window::WindowBuilder::new(app, "tray-host")
                .title(id.display_name)
                .inner_size(1.0, 1.0)
                .visible(false)
                .skip_taskbar(true)
                .decorations(false)
                .build()?;
            if let Ok(h) = host.hwnd() {
                session::install(h.0 as isize);
            }

            let _ = APP.set(app.handle().clone());
            if let Err(e) = tray::setup(app.handle()) {
                tracing::warn!(err = %e, "tray.error");
            }

            if start_hidden && UNLOAD_WEBVIEW.load(Ordering::SeqCst) {
                if let Some(st) = app.try_state::<AppState>() {
                    st.core.block_on(st.core.handle.set_hidden(true));
                }
                tracing::info!("startup.lazy_tray_only");
            } else {
                let _ = create_main_window(app.handle(), id, !start_hidden)?;
            }

            game_mode::recover_on_start(app.handle());
            updater::start_background(app.handle());
            let pending: Vec<String> = PENDING_ACTIVATION.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
            for a in pending {
                on_toast_activated(a);
            }
            if want_spike_toast {
                spike_toast(id, &icon);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if MINIMIZE_TO_TRAY.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                    if let Some(st) = window.app_handle().try_state::<AppState>() {
                        st.core.block_on(st.core.handle.set_hidden(true));
                    }
                    if UNLOAD_WEBVIEW.load(Ordering::SeqCst) {
                        let gen = HIDE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
                        let handle = window.app_handle().clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(WEBVIEW_UNLOAD_DELAY_SECS));
                            if HIDE_GEN.load(Ordering::SeqCst) != gen || !UNLOAD_WEBVIEW.load(Ordering::SeqCst) {
                                return;
                            }
                            let h = handle.clone();
                            let _ = handle.run_on_main_thread(move || {
                                if HIDE_GEN.load(Ordering::SeqCst) != gen {
                                    return;
                                }
                                if let Some(w) = h.get_webview_window("main") {
                                    if !w.is_visible().unwrap_or(true) {
                                        let _ = w.destroy();
                                        if let Some(st) = h.try_state::<AppState>() {
                                            let core = st.core.handle.clone();
                                            st.core.spawn(async move {
                                                core.view_changed(None, None, None).await;
                                            });
                                        }
                                        tracing::info!("window.unloaded_in_tray");
                                    }
                                }
                            });
                        });
                    }
                } else {
                    quit(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            crate::commands::core::core_subscribe,
            crate::commands::core::ui_ready,
            crate::commands::core::ui_view_changed,
            crate::commands::core::manifests_rescan,
            crate::commands::core::module_refresh,
            crate::commands::core::refresh_all,
            crate::commands::core::notif_mark_read,
            crate::commands::core::ui_intent_ack,
            crate::commands::core::app_quit,
            crate::os::game_mode::game_mode_view,
            crate::os::game_mode::game_mode_toggle,
            crate::os::game_mode::game_mode_preview,
            crate::os::game_mode::game_mode_dismiss,
            crate::os::game_mode::game_mode_open_config,
            crate::os::updater::update_status,
            crate::os::updater::update_check,
            crate::os::updater::update_install,
            crate::os::updater::update_open_release,
            crate::commands::modules::log_tail,
            crate::commands::modules::log_open_in_explorer,
            crate::commands::modules::action_run,
            crate::commands::modules::edits_apply_restart,
            crate::commands::modules::edits_apply_reload,
            crate::commands::modules::var_put,
            crate::commands::modules::var_reveal,
            crate::commands::modules::var_copy,
            crate::commands::modules::edits_discard,
            crate::commands::settings::settings_update,
            crate::commands::settings::agent_token_set,
            crate::commands::settings::agent_token_delete,
            crate::commands::settings::open_logs_dir,
            crate::commands::settings::diagnostics_summary,
            crate::commands::settings::autostart_query,
            crate::commands::settings::autostart_set,
            crate::commands::settings::toast_example,
            crate::commands::tickets::tickets_list,
            crate::commands::tickets::tickets_get,
            crate::commands::tickets::tickets_set_local,
            crate::commands::tickets::tickets_prompts,
            crate::commands::tickets::tickets_prompt_preview,
            crate::commands::tickets::tickets_import_html,
            crate::commands::tickets::tickets_handoff_gui,
            crate::commands::tickets::tickets_run_cli,
            crate::commands::tickets::tickets_cancel_cli,
            crate::commands::tickets::tickets_open_path,
            crate::commands::tickets::tickets_open_attachment,
        ]);

    let mut ctx = tauri::generate_context!();
    ctx.config_mut().identifier = id.single_instance_id.to_string();
    ctx.config_mut().product_name = Some(id.display_name.to_string());
    let app = app.build(ctx);

    let app = match app {
        Ok(a) => a,
        Err(e) => {
            tracing::error!(err = %e, "startup.failed");
            return 1;
        }
    };

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { .. } = event {
            // Graceful: финальный flush + отмена акторов ≤ 2 с (§3.13). При завершении сеанса
            // это уже сделал обработчик WM_ENDSESSION, и повтор ничего не делает.
            shutdown_now(app_handle);
        }
    });
    0
}

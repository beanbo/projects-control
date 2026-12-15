//! Трей (§3.13 + промпт трея): иконка по худшему статусу, тултип из трёх строк и
//! контекстное меню, которое пересобирается из текущего снимка при каждом открытии.
//!
//! Снимок приходит из outbox по **отправленным** секциям — трей и окно всегда
//! показывают одно и то же (§3.6). Пункты действий модулей открывают окно
//! и тот же диалог подтверждения, что и кнопки модуля.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use pc_core::ports::{OsPort, TrayView};
use pc_core::store::settings::DndMode;
use pc_core::view::UiIntent;
use pc_core::{ModuleId, Status5};

use crate::app_state::AppState;
use crate::os::game_mode::{self, Mode, Phase};

/// Иконка не мигает: между сменами не меньше этого интервала (§2 промпта).
const ICON_MIN_GAP: Duration = Duration::from_secs(5);
/// Тултип Windows обрезает длиннее — считаем сами (§2 промпта).
const TOOLTIP_MAX: usize = 127;
/// `statusText · statusDetail` в шапке подменю.
const HEAD_MAX: usize = 48;

const ICON_OK: &[u8] = include_bytes!("../../icons/tray/tray-32-ok.png");
const ICON_WARN: &[u8] = include_bytes!("../../icons/tray/tray-32-warn.png");
const ICON_ERR: &[u8] = include_bytes!("../../icons/tray/tray-32-err.png");
const ICON_IDLE: &[u8] = include_bytes!("../../icons/tray/tray-32-idle.png");
const ICON_GAME: &[u8] = include_bytes!("../../icons/tray/tray-32-game.png");

const DOT_OK: &[u8] = include_bytes!("../../icons/tray/menu-dot-ok.png");
const DOT_DEGRADED: &[u8] = include_bytes!("../../icons/tray/menu-dot-degraded.png");
const DOT_SUSPECT: &[u8] = include_bytes!("../../icons/tray/menu-dot-suspect.png");
const DOT_ERR: &[u8] = include_bytes!("../../icons/tray/menu-dot-err.png");
const DOT_IDLE: &[u8] = include_bytes!("../../icons/tray/menu-dot-idle.png");

static TRAY: OnceLock<tauri::tray::TrayIcon> = OnceLock::new();
/// Последний снимок из ядра.
static VIEW: Mutex<Option<TrayView>> = Mutex::new(None);
/// Снимок, по которому собрано открытое меню: по нему разбираются индексы пунктов.
static MENU_VIEW: Mutex<Option<TrayView>> = Mutex::new(None);
/// «Не беспокоить»: режим и момент окончания (epoch ms). Зеркало `settings.toasts`.
static DND: Mutex<(DndMode, u64)> = Mutex::new((DndMode::Off, 0));
/// Час окончания тихих часов (для пункта «До утра»).
static QUIET_END_HOUR: AtomicU8 = AtomicU8::new(8);
/// Идёт внеочередной опрос — пункт «Проверить всё сейчас» показывает «Проверяю…».
static REFRESHING: AtomicBool = AtomicBool::new(false);
/// Кэш автозапуска: `query` ходит в планировщик через COM, в сборке меню это дорого.
static AUTOSTART: AtomicBool = AtomicBool::new(false);
static ICON: Mutex<IconState> = Mutex::new(IconState { shown: None, changed_at: None, scheduled: false, retries: 0 });

struct IconState {
    shown: Option<TrayIcon>,
    changed_at: Option<Instant>,
    scheduled: bool,
    retries: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayIcon {
    Status(Option<Status5>),
    Game,
}

// ─── строки ──────────────────────────────────────────────────────────────────

/// Русское склонение по числу: формы для 1, 2–4, 5+.
fn plural(n: u32, forms: [&'static str; 3]) -> &'static str {
    let a = n % 100;
    let b = a % 10;
    if (11..=19).contains(&a) {
        forms[2]
    } else if (2..=4).contains(&b) {
        forms[1]
    } else if b == 1 {
        forms[0]
    } else {
        forms[2]
    }
}

/// Слово статуса в правой колонке (§3 промпта).
fn status_word(s: Option<Status5>) -> &'static str {
    match s {
        Some(Status5::Ok) => "в сети",
        Some(Status5::Degraded) => "деградация",
        Some(Status5::Suspect) => "подозрение",
        Some(Status5::Err) => "сбой",
        Some(Status5::Idle) => "остановлен",
        None => "нет данных",
    }
}

/// Обрезка по границе символов с многоточием.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Правая колонка пункта: Win32 рисует текст после `\t` в колонке акселераторов.
fn row(label: &str, right: &str) -> String {
    if right.is_empty() {
        label.to_string()
    } else {
        format!("{label}\t{right}")
    }
}

/// «2 сбоя · 1 деградация · 1 подозрение» либо «все в сети».
fn summary(v: &TrayView) -> String {
    let count = |s: Status5| v.modules.iter().filter(|m| m.status == Some(s)).count() as u32;
    let mut parts: Vec<String> = Vec::new();
    let err = count(Status5::Err);
    if err > 0 {
        parts.push(format!("{err} {}", plural(err, ["сбой", "сбоя", "сбоев"])));
    }
    let deg = count(Status5::Degraded);
    if deg > 0 {
        parts.push(format!("{deg} {}", plural(deg, ["деградация", "деградации", "деградаций"])));
    }
    let sus = count(Status5::Suspect);
    if sus > 0 {
        parts.push(format!("{sus} {}", plural(sus, ["подозрение", "подозрения", "подозрений"])));
    }
    if parts.is_empty() {
        "все в сети".to_string()
    } else {
        parts.join(" · ")
    }
}

/// «до 13:41» для активного «не беспокоить».
fn dnd_until_label() -> Option<String> {
    let (mode, until) = *DND.lock().unwrap();
    if mode == DndMode::Off || until <= now_ms() {
        return None;
    }
    let t = chrono::DateTime::from_timestamp_millis(until as i64)?;
    Some(format!("до {}", t.with_timezone(&chrono::Local).format("%H:%M")))
}

/// Три строки, ≤ 127 символов (§2 промпта).
fn tooltip(v: &TrayView) -> String {
    let mut third: Vec<String> = Vec::new();
    if let Some(t) = &v.polled_at {
        third.push(format!("Обновлено {t}"));
    }
    if v.attn_total > 0 {
        let w = plural(v.attn_total, ["новое", "новых", "новых"]);
        third.push(format!("{} {w} в уведомлениях", v.attn_total));
    }
    // «Не беспокоить» показывается в строке-сводке меню и в подвале центра — в тултипе его нет (§2, §4).
    let mut lines = vec!["Projects control".to_string(), summary(v)];
    if !third.is_empty() {
        lines.push(third.join(" · "));
    }
    clip(&lines.join("\n"), TOOLTIP_MAX)
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

// ─── иконка ──────────────────────────────────────────────────────────────────

fn icon_bytes(worst: Option<Status5>) -> &'static [u8] {
    match worst {
        Some(Status5::Err) => ICON_ERR,
        Some(Status5::Degraded) | Some(Status5::Suspect) => ICON_WARN,
        Some(Status5::Ok) => ICON_OK,
        Some(Status5::Idle) | None => ICON_IDLE,
    }
}

fn dot(status: Option<Status5>) -> Option<Image<'static>> {
    let b = match status {
        Some(Status5::Ok) => DOT_OK,
        Some(Status5::Degraded) => DOT_DEGRADED,
        Some(Status5::Suspect) => DOT_SUSPECT,
        Some(Status5::Err) => DOT_ERR,
        Some(Status5::Idle) | None => DOT_IDLE,
    };
    Image::from_bytes(b).ok()
}

/// Смены между значками статуса ограничены частотой. Вход и выход из игры видны сразу.
/// Вызовы сериализованы в главном потоке, отложенный вызов берёт актуальный снимок.
fn apply_icon(app: &AppHandle, target: TrayIcon) {
    let mut g = ICON.lock().unwrap();
    if g.shown == Some(target) {
        return;
    }
    let wait = match (g.shown, target, g.changed_at) {
        (Some(TrayIcon::Status(_)), TrayIcon::Status(_), Some(t)) => ICON_MIN_GAP.saturating_sub(t.elapsed()),
        _ => Duration::ZERO,
    };
    if wait.is_zero() {
        drop(g);
        let bytes = match target {
            TrayIcon::Status(worst) => icon_bytes(worst),
            TrayIcon::Game => ICON_GAME,
        };
        if let (Some(tray), Ok(img)) = (TRAY.get(), Image::from_bytes(bytes)) {
            match tray.set_icon(Some(img)) {
                Ok(()) => {
                    let mut state = ICON.lock().unwrap();
                    state.shown = Some(target);
                    state.changed_at = Some(Instant::now());
                    state.retries = 0;
                    tracing::debug!(?target, "tray.updated");
                }
                Err(error) => {
                    tracing::warn!(%error, "tray.icon_failed");
                    let delay = {
                        let mut state = ICON.lock().unwrap();
                        let backoff = [1u64, 3, 6, 12];
                        let idx = state.retries as usize;
                        if !state.scheduled && idx < backoff.len() {
                            state.scheduled = true;
                            state.retries += 1;
                            Some(Duration::from_secs(backoff[idx]))
                        } else {
                            None
                        }
                    };
                    if let Some(delay) = delay {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(delay);
                            ICON.lock().unwrap().scheduled = false;
                            refresh_appearance(&handle);
                        });
                    }
                }
            }
        }
    } else if !g.scheduled {
        g.scheduled = true;
        drop(g);
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            ICON.lock().unwrap().scheduled = false;
            refresh_appearance(&handle);
        });
    }
}

pub fn refresh_appearance(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(tray) = TRAY.get() else { return };
        let view = VIEW.lock().unwrap().clone().unwrap_or_default();
        let status = game_mode::status(&handle);
        let phase = status.map(|(p, _)| p);
        let mode = status.and_then(|(_, m)| m);
        let target = if phase == Some(Phase::On) { TrayIcon::Game } else { TrayIcon::Status(view.worst) };
        apply_icon(&handle, target);
        let text = tooltip(&view);
        let plus = mode == Some(Mode::Plus);
        let caption = match phase {
            Some(Phase::On) => Some(if plus { "Игровой режим+ включён" } else { "Игровой режим включён" }),
            Some(Phase::Enabling) => Some(if plus { "Включаю игровой режим+…" } else { "Включаю игровой режим…" }),
            Some(Phase::Restoring) => Some(if plus { "Восстанавливаю после игрового режима+…" } else { "Восстанавливаю после игрового режима…" }),
            Some(Phase::NeedsRestore) => Some(if plus { "Требуется восстановление после игрового режима+" } else { "Требуется восстановление после игрового режима" }),
            _ => None,
        };
        let text = if let Some(caption) = caption {
            clip(&text.replacen("Projects control", caption, 1), TOOLTIP_MAX)
        } else {
            text
        };
        let _ = tray.set_tooltip(Some(text));
    });
}

// ─── меню ────────────────────────────────────────────────────────────────────

fn dnd_items(app: &AppHandle) -> tauri::Result<Submenu<tauri::Wry>> {
    let (mode, until) = *DND.lock().unwrap();
    let active = until > now_ms();
    let at = |h: i64| {
        (chrono::Local::now() + chrono::Duration::hours(h)).format("%H:%M").to_string()
    };
    let off = CheckMenuItem::with_id(app, "dnd:off", "Выкл", true, !active, None::<&str>)?;
    let h1 = CheckMenuItem::with_id(app, "dnd:1h", row("На 1 час", &format!("до {}", at(1))), true, active && mode == DndMode::H1, None::<&str>)?;
    let h4 = CheckMenuItem::with_id(app, "dnd:4h", row("На 4 часа", &format!("до {}", at(4))), true, active && mode == DndMode::H4, None::<&str>)?;
    let end_h = QUIET_END_HOUR.load(Ordering::SeqCst).min(23);
    let morning = CheckMenuItem::with_id(app, "dnd:morning", row("До утра", &format!("до {end_h:02}:00 · тихие часы")), true, active && mode == DndMode::Morning, None::<&str>)?;
    let label = dnd_until_label().unwrap_or_else(|| "выкл".to_string());
    Submenu::with_id_and_items(app, "dnd", row("Не беспокоить", &label), true, &[&off, &h1, &h4, &morning])
}

/// Подменю модуля: шапка со статусом, переходы, действия агента, копирование.
fn module_menu(app: &AppHandle, i: usize, m: &pc_core::ports::TrayModule) -> tauri::Result<Submenu<tauri::Wry>> {
    let head_text = if m.status_detail.is_empty() {
        m.status_text.clone()
    } else {
        format!("{} · {}", m.status_text, m.status_detail)
    };
    // Точку статуса некуда повесить на сам пункт-подменю (у `Submenu` в muda нет иконки),
    // поэтому цветная точка стоит на шапке подменю.
    let head = IconMenuItem::with_id(app, format!("m:{i}:head"), clip(&head_text, HEAD_MAX), false, dot(m.status), None::<&str>)?;
    let open = MenuItem::with_id(app, format!("m:{i}:open"), "Открыть модуль", true, None::<&str>)?;
    let events = MenuItem::with_id(
        app,
        format!("m:{i}:events"),
        row("События", &if m.attn > 0 { format!("{} {}", m.attn, plural(m.attn, ["новое", "новых", "новых"])) } else { String::new() }),
        true,
        None::<&str>,
    )?;
    let copy = MenuItem::with_id(app, format!("m:{i}:copy"), "Скопировать статус", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;

    let mut items: Vec<Box<dyn tauri::menu::IsMenuItem<tauri::Wry>>> = Vec::new();
    items.push(Box::new(head));
    items.push(Box::new(sep1));
    items.push(Box::new(open));
    items.push(Box::new(events));
    items.push(Box::new(sep2));
    // Действия — те же, что кнопки модуля: список объявляет агент. Многоточие в подписи
    // означает, что пункт откроет окно и диалог подтверждения, а не выполнит действие.
    if let Some(reason) = &m.actions_blocked {
        items.push(Box::new(MenuItem::with_id(app, format!("m:{i}:noact"), row("Действия", reason), false, None::<&str>)?));
    }
    for (j, a) in m.actions.iter().enumerate() {
        items.push(Box::new(MenuItem::with_id(app, format!("m:{i}:a:{j}"), row(&format!("{}…", a.label), &a.hint), a.enabled, None::<&str>)?));
    }
    items.push(Box::new(sep3));
    items.push(Box::new(copy));

    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = items.iter().map(|b| b.as_ref()).collect();
    Submenu::with_id_and_items(app, format!("m:{i}"), row(&m.name, status_word(m.status)), true, &refs)
}

/// Собрать меню целиком из текущего снимка (§3 промпта).
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let view = VIEW.lock().unwrap().clone().unwrap_or_default();

    let open = MenuItem::with_id(app, "open", "Открыть Projects control", true, None::<&str>)?;
    let mut line = summary(&view);
    if let Some(t) = &view.polled_at {
        line.push_str(&format!(" · опрос {t}"));
    }
    if let Some(u) = dnd_until_label() {
        line.push_str(&format!(" · тихо {u}"));
    }
    let summary_item = MenuItem::with_id(app, "summary", line, false, None::<&str>)?;

    let notif = MenuItem::with_id(
        app,
        "notif",
        row("Уведомления", &if view.attn_total > 0 { format!("{} {}", view.attn_total, plural(view.attn_total, ["новое", "новых", "новых"])) } else { String::new() }),
        true,
        None::<&str>,
    )?;
    let refreshing = REFRESHING.load(Ordering::SeqCst);
    let refresh = MenuItem::with_id(app, "refresh", if refreshing { "Проверяю…" } else { "Проверить всё сейчас" }, !refreshing, None::<&str>)?;
    let autostart = CheckMenuItem::with_id(app, "autostart", "Запуск при входе в Windows", true, AUTOSTART.load(Ordering::SeqCst), None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Настройки…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
    let dnd = dnd_items(app)?;

    let mut items: Vec<Box<dyn tauri::menu::IsMenuItem<tauri::Wry>>> = Vec::new();
    items.push(Box::new(open));
    items.push(Box::new(summary_item));
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    for (i, m) in view.modules.iter().enumerate() {
        items.push(Box::new(module_menu(app, i, m)?));
    }
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(notif));
    items.push(Box::new(dnd));
    items.push(Box::new(refresh));
    if let Some((phase, active_mode)) = game_mode::status(app) {
        let std_active = active_mode == Some(Mode::Standard);
        let plus_active = active_mode == Some(Mode::Plus);
        let (std_label, std_enabled) = match phase {
            Phase::Off => ("Игровой режим", true),
            Phase::Enabling if std_active => ("Включаю игровой режим…", false),
            Phase::Restoring if std_active => ("Восстанавливаю после игрового режима…", false),
            Phase::NeedsRestore if std_active => ("Восстановить после игрового режима…", true),
            Phase::On if std_active => ("Игровой режим", true),
            _ => ("Игровой режим", false),
        };
        let std_item = CheckMenuItem::with_id(app, "game-mode", std_label, std_enabled, phase == Phase::On && std_active, None::<&str>)?;
        items.push(Box::new(std_item));

        if game_mode::has_plus_config(app) {
            let (plus_label, plus_enabled) = match phase {
                Phase::Off => ("Игровой режим+", true),
                Phase::Enabling if plus_active => ("Включаю игровой режим+…", false),
                Phase::Restoring if plus_active => ("Восстанавливаю после игрового режима+…", false),
                Phase::NeedsRestore if plus_active => ("Восстановить после игрового режима+…", true),
                Phase::On if plus_active => ("Игровой режим+", true),
                _ => ("Игровой режим+", false),
            };
            let plus_item = CheckMenuItem::with_id(app, "game-mode-plus", plus_label, plus_enabled, phase == Phase::On && plus_active, None::<&str>)?;
            items.push(Box::new(plus_item));
        }
    }
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    if let Some(ver) = crate::os::updater::available_version(app) {
        let upd = MenuItem::with_id(app, "update", row("Обновление", &format!("v{ver}")), true, None::<&str>)?;
        items.push(Box::new(upd));
    }
    items.push(Box::new(autostart));
    items.push(Box::new(settings));
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(quit));

    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = items.iter().map(|b| b.as_ref()).collect();
    *MENU_VIEW.lock().unwrap() = Some(view);
    Menu::with_items(app, &refs)
}

fn show_menu(app: AppHandle) {
    // Из обработчика трея выходим до входа в модальный цикл TrackPopupMenu.
    // Используем постоянное нативное окно `tray-host`, чтобы меню работало даже при выгруженном WebView2.
    tauri::async_runtime::spawn(async move {
        let handle = app.clone();
        let result = app.run_on_main_thread(move || {
            let menu = match build_menu(&handle) {
                Ok(m) => m,
                Err(error) => {
                    tracing::warn!(%error, "tray.menu_failed");
                    return;
                }
            };
            let res = if let Some(host) = handle.get_window("tray-host") {
                host.popup_menu(&menu)
            } else if let Some(window) = handle.get_webview_window("main") {
                window.popup_menu(&menu)
            } else {
                return;
            };
            if let Err(error) = res {
                tracing::warn!(%error, "tray.menu_failed");
            }
        });
        if let Err(error) = result {
            tracing::warn!(%error, "tray.menu_failed");
        }
    });
}

// ─── обработчики ─────────────────────────────────────────────────────────────

/// Показать окно и передать интент ядру — тот же путь, что у активации тоста (§3.10).
fn intent(app: &AppHandle, intent: UiIntent) {
    if let Some(st) = app.try_state::<AppState>() {
        let h = st.core.handle.clone();
        st.core.spawn(async move { h.toast_activated(intent).await });
    }
}

fn set_dnd(app: &AppHandle, mode: DndMode) {
    let until = match mode {
        DndMode::Off => 0,
        DndMode::H1 => now_ms() + 3_600_000,
        DndMode::H4 => now_ms() + 4 * 3_600_000,
        // «До утра» — конец тихих часов, сегодня или завтра.
        DndMode::Morning => {
            let now = chrono::Local::now();
            let end_h = QUIET_END_HOUR.load(Ordering::SeqCst).min(23) as u32;
            let today = now.date_naive().and_hms_opt(end_h, 0, 0).unwrap_or_default();
            let at = if now.naive_local() < today { today } else { today + chrono::Duration::days(1) };
            at.and_local_timezone(chrono::Local).single().map(|t| t.timestamp_millis().max(0) as u64).unwrap_or(0)
        }
    };
    *DND.lock().unwrap() = (mode, until);
    let mode_s = match mode {
        DndMode::Off => "off",
        DndMode::H1 => "1h",
        DndMode::H4 => "4h",
        DndMode::Morning => "morning",
    };
    if let Some(st) = app.try_state::<AppState>() {
        let h = st.core.handle.clone();
        let patch = serde_json::json!({ "toasts": { "dnd": mode_s, "dnd_until_ms": until } });
        // `base` важен только для `manifest_paths` — здесь его не проверяют.
        st.core.spawn(async move {
            let _ = h.settings_update(patch, 0).await;
        });
    }
    refresh_appearance(app);
}

fn copy_status(m: &pc_core::ports::TrayModule) {
    let mut parts = vec![m.status_text.clone()];
    if !m.status_detail.is_empty() {
        parts.push(m.status_detail.clone());
    }
    if let Some(t) = &m.polled_at {
        parts.push(t.clone());
    }
    let text = format!("{} — {}", m.name, parts.join(" · "));
    let _ = crate::bridge::OsAdapter.clipboard(&text);
}

fn on_menu(app: &AppHandle, id: &str) {
    // Пункты модулей адресуются индексом в снимке, по которому собрано меню.
    if let Some(rest) = id.strip_prefix("m:") {
        let (idx, tail) = match rest.split_once(':') {
            Some(v) => v,
            None => return,
        };
        let Ok(i) = idx.parse::<usize>() else { return };
        let guard = MENU_VIEW.lock().unwrap();
        let Some(m) = guard.as_ref().and_then(|v| v.modules.get(i)).cloned() else { return };
        drop(guard);
        let mid = ModuleId::new(m.id.as_str().to_string());
        match tail {
            "open" => intent(app, UiIntent::OpenModule { id: mid, tab: "state".into() }),
            "events" => intent(app, UiIntent::OpenModule { id: mid, tab: "events".into() }),
            "copy" => copy_status(&m),
            t => {
                if let Some(j) = t.strip_prefix("a:").and_then(|s| s.parse::<usize>().ok()) {
                    if let Some(a) = m.actions.get(j) {
                        intent(app, UiIntent::ConfirmAction { id: mid, action_id: a.id.clone() });
                    }
                }
            }
        }
        return;
    }
    match id {
        "open" => crate::app::show_main(app),
        "notif" => crate::app::open_route(app, "notifications"),
        "settings" | "update" => crate::app::open_route(app, "settings"),
        "refresh" => {
            REFRESHING.store(true, Ordering::SeqCst);
            if let Some(st) = app.try_state::<AppState>() {
                let h = st.core.handle.clone();
                st.core.spawn(async move { h.refresh_all().await });
            }
            // Опрос идёт асинхронно: снять пометку, даже если статусы не изменятся.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(5));
                REFRESHING.store(false, Ordering::SeqCst);
            });
        }
        "autostart" => {
            let want = !AUTOSTART.load(Ordering::SeqCst);
            std::thread::spawn(move || {
                let id = crate::profile::identity();
                let exe = std::env::current_exe().unwrap_or_default();
                let r = if want { crate::os::autostart::enable(id, &exe) } else { crate::os::autostart::disable(id) };
                match r {
                    Ok(()) => {
                        AUTOSTART.store(want, Ordering::SeqCst);
                        tracing::info!(enabled = want, "autostart.set");
                    }
                    Err(e) => tracing::warn!(err = %e, "autostart.error"),
                }
            });
        }
        "dnd:off" => set_dnd(app, DndMode::Off),
        "dnd:1h" => set_dnd(app, DndMode::H1),
        "dnd:4h" => set_dnd(app, DndMode::H4),
        "dnd:morning" => set_dnd(app, DndMode::Morning),
        "game-mode" => game_mode::toggle_mode(app, Mode::Standard),
        "game-mode-plus" => game_mode::toggle_mode(app, Mode::Plus),
        "quit" => crate::app::quit(app),
        _ => {}
    }
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    // Восстановить «не беспокоить» и автозапуск: меню собирается из кэша, без похода в COM.
    let id = crate::profile::identity();
    if let Some(t) = std::fs::read_to_string(id.state_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("toasts").cloned())
    {
        let until = t.get("dnd_until_ms").and_then(|v| v.as_u64()).unwrap_or(0);
        let mode = match t.get("dnd").and_then(|v| v.as_str()).unwrap_or("off") {
            "1h" => DndMode::H1,
            "4h" => DndMode::H4,
            "morning" => DndMode::Morning,
            _ => DndMode::Off,
        };
        *DND.lock().unwrap() = (mode, until);
        if let Some(h) = t.get("quiet_end_hour").and_then(|v| v.as_u64()) {
            QUIET_END_HOUR.store(h.min(23) as u8, Ordering::SeqCst);
        }
    }
    std::thread::spawn(move || {
        if let Ok(Some(info)) = crate::os::autostart::query(id) {
            AUTOSTART.store(info.enabled, Ordering::SeqCst);
        }
    });

    let tray = TrayIconBuilder::with_id("pc-tray")
        .icon(Image::from_bytes(icon_bytes(None))?)
        .tooltip("Projects control")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id.as_ref()))
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle().clone();
            match event {
                // Меню собирается и открывается по отпусканию кнопки. Замена HMENU
                // в момент нативного открытия могла оставить видимым пустой popup.
                TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Up, .. } => {
                    show_menu(app);
                }
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                    crate::app::show_main(&app);
                }
                _ => {}
            }
        })
        .build(app)?;
    let _ = TRAY.set(tray);
    Ok(())
}

/// Синхронизировать DND и час окончания тихих часов при изменении настроек из окна.
pub fn sync_dnd(app: &AppHandle, toasts: &pc_core::store::settings::ToastSettings) {
    *DND.lock().unwrap() = (toasts.dnd, toasts.dnd_until_ms);
    QUIET_END_HOUR.store(toasts.quiet_end_hour.min(23), Ordering::SeqCst);
    refresh_appearance(app);
}

/// Новый снимок из ядра: иконка, тултип и данные для следующей сборки меню.
pub fn update(view: &TrayView) {
    *VIEW.lock().unwrap() = Some(view.clone());
    REFRESHING.store(false, Ordering::SeqCst);
    if let Some(tray) = TRAY.get() {
        refresh_appearance(tray.app_handle());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::ports::TrayModule;

    fn m(name: &str, st: Option<Status5>, attn: u32) -> TrayModule {
        TrayModule {
            id: ModuleId::new(name.to_lowercase()),
            name: name.into(),
            status: st,
            status_text: String::new(),
            status_detail: String::new(),
            attn,
            polled_at: Some("12:41".into()),
            actions: Vec::new(),
            actions_blocked: None,
        }
    }

    fn view() -> TrayView {
        TrayView {
            modules: vec![
                m("OpenTodo", Some(Status5::Err), 2),
                m("Бот паркинга 7.57", Some(Status5::Err), 1),
                m("Home Assistant", Some(Status5::Degraded), 1),
                m("Cherry Quarter", Some(Status5::Suspect), 1),
                m("Print Studio", Some(Status5::Ok), 0),
            ],
            worst: Some(Status5::Err),
            attn_total: 5,
            polled_at: Some("12:41".into()),
        }
    }

    #[test]
    fn plural_follows_russian_forms() {
        let f = ["сбой", "сбоя", "сбоев"];
        assert_eq!(plural(1, f), "сбой");
        assert_eq!(plural(2, f), "сбоя");
        assert_eq!(plural(5, f), "сбоев");
        assert_eq!(plural(11, f), "сбоев");
        assert_eq!(plural(21, f), "сбой");
        assert_eq!(plural(22, f), "сбоя");
        assert_eq!(plural(0, f), "сбоев");
    }

    #[test]
    fn summary_matches_layout() {
        assert_eq!(summary(&view()), "2 сбоя · 1 деградация · 1 подозрение");
        let v = TrayView {
            modules: vec![
                m("A", Some(Status5::Degraded), 0),
                m("B", Some(Status5::Degraded), 0),
                m("C", Some(Status5::Degraded), 0),
                m("D", Some(Status5::Degraded), 0),
                m("E", Some(Status5::Suspect), 0),
                m("F", Some(Status5::Suspect), 0),
            ],
            worst: Some(Status5::Degraded),
            attn_total: 0,
            polled_at: None,
        };
        assert_eq!(summary(&v), "4 деградации · 2 подозрения");
    }

    #[test]
    fn summary_says_all_online_when_clean() {
        let v = TrayView { modules: vec![m("Print Studio", Some(Status5::Ok), 0)], worst: Some(Status5::Ok), attn_total: 0, polled_at: None };
        assert_eq!(summary(&v), "все в сети");
    }

    #[test]
    fn tooltip_is_three_lines_within_limit() {
        let t = tooltip(&view());
        assert_eq!(t, "Projects control
2 сбоя · 1 деградация · 1 подозрение
Обновлено 12:41 · 5 новых в уведомлениях");
        assert_eq!(t.lines().count(), 3);
        assert!(t.chars().count() <= TOOLTIP_MAX);
    }

    #[test]
    fn tooltip_clipped_to_limit() {
        let mut v = view();
        v.modules = (0..40).map(|i| m(&format!("Модуль {i}"), Some(Status5::Err), 1)).collect();
        v.attn_total = 40;
        assert!(tooltip(&v).chars().count() <= TOOLTIP_MAX);
    }

    #[test]
    fn status_words_match_spec() {
        assert_eq!(status_word(Some(Status5::Ok)), "в сети");
        assert_eq!(status_word(Some(Status5::Degraded)), "деградация");
        assert_eq!(status_word(Some(Status5::Suspect)), "подозрение");
        assert_eq!(status_word(Some(Status5::Err)), "сбой");
        assert_eq!(status_word(Some(Status5::Idle)), "остановлен");
    }

    #[test]
    fn right_column_uses_tab() {
        assert_eq!(row("Print Studio", "в сети"), "Print Studio	в сети");
        assert_eq!(row("Выход", ""), "Выход");
    }

    #[test]
    fn head_is_clipped_by_chars() {
        let long = "а".repeat(80);
        let c = clip(&long, HEAD_MAX);
        assert_eq!(c.chars().count(), HEAD_MAX);
        assert!(c.ends_with('…'));
    }
}

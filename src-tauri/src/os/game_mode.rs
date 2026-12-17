//! Локальный игровой режим из трея («Игровой режим» и «Игровой режим+»).
//! Перед изменением состояния сохраняем атомарный план восстановления.

use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::prelude::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::commands::modules::CommandError;
use crate::profile::Identity;

const TARGETS_FILE: &str = "game-mode-targets.json";
const PLUS_TARGETS_FILE: &str = "game-mode-plus-targets.json";
const SESSION_FILE: &str = "game-mode-session.json";
const ADAPTER: &str = include_str!("game_mode.ps1");
const PLUS_ADAPTER: &str = include_str!("game_mode_plus.ps1");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Standard,
    Plus,
}

impl Mode {
    pub fn title(self) -> &'static str {
        match self {
            Mode::Standard => "Игровой режим",
            Mode::Plus => "Игровой режим+",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Off,
    Enabling,
    On,
    Restoring,
    NeedsRestore,
}

#[derive(Clone, Serialize)]
pub struct TargetView {
    name: String,
    category: &'static str,
    state: &'static str,
    detail: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct StepTiming {
    step: String,
    ms: u64,
    ok: bool,
    error: Option<String>,
}

#[derive(Clone, Default, Serialize)]
struct GameTargetsView {
    vm: Option<TargetView>,
    service: Option<TargetView>,
    targets: Vec<TargetView>,
    steps: Vec<StepTiming>,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct GameView {
    phase: Phase,
    mode: Option<Mode>,
    has_standard: bool,
    has_plus: bool,
    #[serde(flatten)]
    targets: GameTargetsView,
}

// ─── стандартный режим (schema = 1) ──────────────────────────────────────────

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Targets {
    vm_name: String,
    task_name: String,
    pause_file: String,
    service_module: String,
    service_port: u16,
    health_path: String,
    shutdown_path: String,
    shutdown_header: Option<RequestHeader>,
}

#[derive(Clone, Deserialize, Serialize)]
struct RequestHeader {
    name: String,
    value: String,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Running {
    vm: bool,
    service: bool,
}

#[derive(Deserialize, Serialize)]
struct Session {
    schema: u32,
    id: String,
    targets: Targets,
    was_running: Running,
    restore_vm: bool,
    restore_service: bool,
}

// ─── расширенный режим+ (schema = 2) ─────────────────────────────────────────

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusVmState {
    name: String,
    was_running: bool,
    pending_restore: bool,
    #[serde(default = "default_90")]
    stop_timeout_sec: u32,
    #[serde(default = "default_30")]
    start_timeout_sec: u32,
    #[serde(default = "default_120")]
    ready_timeout_sec: u32,
}

fn default_90() -> u32 { 90 }
fn default_30() -> u32 { 30 }
fn default_120() -> u32 { 120 }

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusDockerWslState {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    docker_was_running: bool,
    #[serde(default)]
    wsl_was_running: bool,
    #[serde(default)]
    pending_restore: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusPauseServiceState {
    label: String,
    was_running: bool,
    pending_restore: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusTaskState {
    label: String,
    task_name: String,
    #[serde(default = "default_root_path")]
    task_path: String,
    #[serde(default)]
    elevated: bool,
    #[serde(default)]
    found: bool,
    #[serde(default)]
    was_enabled: bool,
    #[serde(default)]
    was_active: bool,
    #[serde(default)]
    pending_restore: bool,
}

fn default_root_path() -> String { "\\".into() }

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusWinServiceState {
    name: String,
    label: String,
    #[serde(default)]
    found: bool,
    #[serde(default)]
    was_running: bool,
    #[serde(default)]
    pending_restore: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusAppState {
    label: String,
    #[serde(default)]
    elevated: bool,
    #[serde(default)]
    restore_late: bool,
    #[serde(default)]
    was_running: bool,
    #[serde(default)]
    captured_exe: Option<String>,
    #[serde(default)]
    pending_restore: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct PlusSnapshot {
    #[serde(default)]
    vms: Vec<PlusVmState>,
    #[serde(default)]
    docker_wsl: PlusDockerWslState,
    #[serde(default)]
    pause_services: Vec<PlusPauseServiceState>,
    #[serde(default)]
    scheduled_tasks: Vec<PlusTaskState>,
    #[serde(default)]
    windows_services: Vec<PlusWinServiceState>,
    #[serde(default)]
    apps: Vec<PlusAppState>,
}

#[derive(Clone, Deserialize, Serialize)]
struct PlusSession {
    schema: u32,
    mode: Mode,
    id: String,
    config: serde_json::Value,
    #[serde(default)]
    vms: Vec<PlusVmState>,
    #[serde(default)]
    docker_wsl: PlusDockerWslState,
    #[serde(default)]
    pause_services: Vec<PlusPauseServiceState>,
    #[serde(default)]
    scheduled_tasks: Vec<PlusTaskState>,
    #[serde(default)]
    windows_services: Vec<PlusWinServiceState>,
    #[serde(default)]
    apps: Vec<PlusAppState>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ElevSvcStopItem {
    name: String,
    #[allow(dead_code)]
    label: String,
    #[serde(default)]
    was_running: bool,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ElevTaskStopItem {
    task_name: String,
    #[allow(dead_code)]
    label: String,
    #[serde(default)]
    found: bool,
    #[serde(default)]
    was_enabled: bool,
    #[serde(default)]
    was_active: bool,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ElevAppStopItem {
    label: String,
    #[serde(default)]
    stopped: bool,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ElevStopOut {
    #[serde(default)]
    skipped: bool,
    #[serde(default = "default_true")]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    services: Vec<ElevSvcStopItem>,
    #[serde(default)]
    tasks: Vec<ElevTaskStopItem>,
    #[serde(default)]
    apps: Vec<ElevAppStopItem>,
}

fn default_true() -> bool { true }

#[derive(Clone, Debug, Default, Deserialize)]
struct ElevRestoreItem {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    task_name: Option<String>,
    #[serde(default)]
    label: String,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ElevRestoreOut {
    #[serde(default)]
    skipped: bool,
    #[serde(default = "default_true")]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    services: Vec<ElevRestoreItem>,
    #[serde(default)]
    tasks: Vec<ElevRestoreItem>,
    #[serde(default)]
    apps: Vec<ElevRestoreItem>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct StepItemOut {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    task_name: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    touched: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ItemsOut {
    #[serde(default)]
    items: Vec<StepItemOut>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct SingleOut {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    touched: bool,
}

// ─── состояние в памяти ──────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct ModeState {
    phase: Phase,
    mode: Option<Mode>,
}

pub struct GameMode {
    dir: PathBuf,
    dev: bool,
    state: Mutex<ModeState>,
    targets: Mutex<GameTargetsView>,
}

#[derive(Clone, Copy)]
enum Operation {
    Enable(Mode),
    Restore,
}

#[derive(Deserialize)]
struct SessionHeader {
    schema: u32,
    #[serde(default)]
    mode: Option<Mode>,
}

fn detect_session_mode(path: &Path) -> Mode {
    read::<SessionHeader>(path)
        .ok()
        .map(|h| match h.mode {
            Some(m) => m,
            None if h.schema == 2 => Mode::Plus,
            None => Mode::Standard,
        })
        .unwrap_or(Mode::Standard)
}

impl GameMode {
    pub fn new(identity: &Identity) -> Self {
        let dir = identity.state_dir();
        let dev = identity.is_dev();
        let session_path = dir.join(SESSION_FILE);
        let state = if !dev && session_path.try_exists().unwrap_or(true) {
            ModeState { phase: Phase::NeedsRestore, mode: Some(detect_session_mode(&session_path)) }
        } else {
            ModeState { phase: Phase::Off, mode: None }
        };
        Self { dir, dev, state: Mutex::new(state), targets: Mutex::new(GameTargetsView::default()) }
    }
}

pub fn phase(app: &AppHandle) -> Option<Phase> {
    let st = app.try_state::<GameMode>()?;
    (!st.dev).then(|| st.state.lock().unwrap().phase)
}

pub fn status(app: &AppHandle) -> Option<(Phase, Option<Mode>)> {
    let st = app.try_state::<GameMode>()?;
    (!st.dev).then(|| {
        let g = st.state.lock().unwrap();
        (g.phase, g.mode)
    })
}

pub fn has_standard_config(app: &AppHandle) -> bool {
    let Some(st) = app.try_state::<GameMode>() else { return false };
    if st.dev {
        return false;
    }
    let active_std = st.state.lock().unwrap().mode == Some(Mode::Standard);
    active_std || st.dir.join(TARGETS_FILE).is_file()
}

pub fn has_plus_config(app: &AppHandle) -> bool {
    let Some(st) = app.try_state::<GameMode>() else { return false };
    if st.dev {
        return false;
    }
    let active_plus = st.state.lock().unwrap().mode == Some(Mode::Plus);
    active_plus || st.dir.join(PLUS_TARGETS_FILE).is_file()
}

/// Уведомить ядро о паузе опроса на время игрового режима (+ окно стабилизации после восстановления).
fn set_core_maintenance(app: &AppHandle, active: bool, grace_sec: u64) {
    if let Some(st) = app.try_state::<crate::app_state::AppState>() {
        let h = st.core.handle.clone();
        st.core.spawn(async move {
            h.set_maintenance(active, grace_sec).await;
        });
    }
}

#[tauri::command]
pub fn game_mode_view(app: AppHandle) -> Option<GameView> {
    let (phase, mode) = status(&app)?;
    let state = app.state::<GameMode>();
    let targets = state.targets.lock().unwrap().clone();
    Some(GameView {
        phase,
        mode,
        has_standard: has_standard_config(&app),
        has_plus: has_plus_config(&app),
        targets,
    })
}

#[tauri::command]
pub fn game_mode_toggle(app: AppHandle, mode: Option<Mode>) {
    match mode {
        Some(m) => toggle_mode(&app, m),
        None => toggle(&app),
    }
}

/// Безопасный предпросмотр целей (только чтение `snapshot`, без изменений системы).
#[tauri::command]
pub async fn game_mode_preview(app: AppHandle, mode: Mode) -> Result<Vec<TargetView>, CommandError> {
    let dir = {
        let st = app.try_state::<GameMode>().ok_or_else(|| CommandError {
            code: "unavailable".into(),
            text: "Игровой режим недоступен.".into(),
        })?;
        if st.dev {
            return Err(CommandError {
                code: "unavailable".into(),
                text: "Игровой режим доступен только в установленной сборке.".into(),
            });
        }
        st.dir.clone()
    };
    tauri::async_runtime::spawn_blocking(move || match mode {
        Mode::Standard => {
            let targets: Targets = read(&dir.join(TARGETS_FILE))?;
            validate_standard_targets(&targets)?;
            let running: Running = run_step("snapshot", &targets, None)?;
            Ok(vec![
                TargetView { name: targets.vm_name, category: "vm", state: if running.vm { "waiting" } else { "originally_off" }, detail: None },
                TargetView { name: targets.task_name, category: "service", state: if running.service { "waiting" } else { "originally_off" }, detail: None },
            ])
        }
        Mode::Plus => {
            let config: serde_json::Value = read(&dir.join(PLUS_TARGETS_FILE))?;
            validate_plus_config(&config)?;
            let snap: PlusSnapshot = run_plus("snapshot", &config, None, false)?;
            Ok(snapshot_to_views(&snap))
        }
    })
    .await
    .map_err(|e| CommandError { code: "internal".into(), text: format!("Предпросмотр прерван: {e}") })?
    .map_err(|text| CommandError { code: "invalid".into(), text })
}

/// Скрыть итог/ошибку карточки, когда режим уже выключен.
#[tauri::command]
pub fn game_mode_dismiss(app: AppHandle) {
    if phase(&app) == Some(Phase::Off) {
        if let Some(st) = app.try_state::<GameMode>() {
            *st.targets.lock().unwrap() = GameTargetsView::default();
            publish(&app);
        }
    }
}

/// Показать файл настройки игрового режима в проводнике Windows.
#[tauri::command]
pub fn game_mode_open_config(app: AppHandle, mode: Mode) -> Result<(), CommandError> {
    let st = app.try_state::<GameMode>().ok_or_else(|| CommandError {
        code: "unavailable".into(),
        text: "Игровой режим недоступен.".into(),
    })?;
    let file = match mode {
        Mode::Standard => st.dir.join(TARGETS_FILE),
        Mode::Plus => st.dir.join(PLUS_TARGETS_FILE),
    };
    let target = if file.is_file() { file } else { st.dir.clone() };
    let mut cmd = Command::new("explorer.exe");
    if target.is_file() {
        cmd.arg(format!("/select,{}", target.display()));
    } else {
        cmd.arg(&target);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| CommandError { code: "os".into(), text: format!("Открыть конфиг: {e}") })
}

fn publish(app: &AppHandle) {
    let _ = app.emit_to("main", "pc-game-mode", ());
}

pub fn toggle(app: &AppHandle) {
    match status(app) {
        Some((Phase::Off, _)) => request(app, Operation::Enable(Mode::Standard), false),
        Some((Phase::On | Phase::NeedsRestore, _)) => request(app, Operation::Restore, false),
        _ => {}
    }
}

pub fn toggle_mode(app: &AppHandle, mode: Mode) {
    match status(app) {
        Some((Phase::Off, _)) => request(app, Operation::Enable(mode), false),
        Some((Phase::On | Phase::NeedsRestore, active)) if active == Some(mode) || active.is_none() => {
            request(app, Operation::Restore, false)
        }
        _ => {}
    }
}

pub fn recover_on_start(app: &AppHandle) {
    if phase(app) == Some(Phase::NeedsRestore) {
        set_core_maintenance(app, true, 0);
        request(app, Operation::Restore, false);
    }
}

/// При обычном выходе сначала восстанавливаем службы вне потока GUI.
pub fn restore_before_quit(app: &AppHandle) -> bool {
    match status(app) {
        Some((Phase::On | Phase::NeedsRestore, _)) => request(app, Operation::Restore, true),
        Some((Phase::Enabling | Phase::Restoring, mode)) => {
            let name = mode.unwrap_or(Mode::Standard).title();
            report(app, name, "Дождись завершения переключения игрового режима.");
        }
        _ => return false,
    }
    true
}

fn request(app: &AppHandle, op: Operation, quit: bool) {
    let state = app.state::<GameMode>();
    let (previous, active_mode) = {
        let mut g = state.state.lock().unwrap();
        let prev = *g;
        let next = match (op, g.phase, g.mode) {
            (Operation::Enable(m), Phase::Off, _) => ModeState { phase: Phase::Enabling, mode: Some(m) },
            (Operation::Restore, Phase::On | Phase::NeedsRestore, m) => {
                let resolved = m.unwrap_or_else(|| detect_session_mode(&state.dir.join(SESSION_FILE)));
                ModeState { phase: Phase::Restoring, mode: Some(resolved) }
            }
            _ => return,
        };
        *g = next;
        (prev, next.mode.unwrap_or(Mode::Standard))
    };
    {
        let mut targets = state.targets.lock().unwrap();
        if matches!(op, Operation::Enable(_)) {
            *targets = GameTargetsView::default();
        } else {
            targets.error = None;
            targets.steps.clear();
        }
    }
    set_core_maintenance(app, true, 0);
    super::tray::refresh_appearance(app);
    publish(app);
    let handle = app.clone();
    let result = std::thread::Builder::new().name("pc-game-mode".into()).spawn(move || {
        let state = handle.state::<GameMode>();
        let path = state.dir.join(SESSION_FILE);
        let result = match (op, active_mode) {
            (Operation::Enable(Mode::Standard), _) => {
                let control = WindowsTargets(&handle);
                enable(&state.dir, &control)
            }
            (Operation::Enable(Mode::Plus), _) => {
                let control = WindowsPlusTargets(&handle);
                enable_plus(&state.dir, &control)
            }
            (Operation::Restore, Mode::Standard) => {
                let control = WindowsTargets(&handle);
                restore(&path, &control)
            }
            (Operation::Restore, Mode::Plus) => {
                let control = WindowsPlusTargets(&handle);
                restore_plus(&path, &control)
            }
        };
        let next_phase = {
            let mut g = state.state.lock().unwrap();
            match (&result, op) {
                (Ok(()), Operation::Enable(m)) => *g = ModeState { phase: Phase::On, mode: Some(m) },
                (Ok(()), Operation::Restore) => *g = ModeState { phase: Phase::Off, mode: None },
                (Err(_), _) if path.try_exists().unwrap_or(true) => {
                    *g = ModeState { phase: Phase::NeedsRestore, mode: Some(detect_session_mode(&path)) };
                }
                (Err(_), _) => *g = ModeState { phase: Phase::Off, mode: None },
            }
            g.phase
        };
        if next_phase == Phase::Off {
            set_core_maintenance(&handle, false, 90);
        }
        super::tray::refresh_appearance(&handle);
        state.targets.lock().unwrap().error = result.as_ref().err().cloned();
        publish(&handle);
        match result {
            Ok(()) => {
                tracing::info!(active = matches!(op, Operation::Enable(_)), ?active_mode, "game_mode.changed");
                if quit {
                    handle.exit(0);
                }
            }
            Err(error) => {
                tracing::warn!(%error, ?active_mode, "game_mode.failed");
                report(&handle, active_mode.title(), &error);
            }
        }
    });
    if let Err(error) = result {
        *state.state.lock().unwrap() = previous;
        if previous.phase == Phase::Off {
            set_core_maintenance(app, false, 15);
        }
        super::tray::refresh_appearance(app);
        let message = format!("Ошибка запуска игрового режима: {error}");
        state.targets.lock().unwrap().error = Some(message.clone());
        publish(app);
        report(app, active_mode.title(), &message);
    }
}

fn report(app: &AppHandle, title: &str, message: &str) {
    let handle = app.clone();
    let title = title.to_owned();
    let message = message.to_owned();
    let _ = app.run_on_main_thread(move || {
        handle.dialog().message(message).title(title).kind(MessageDialogKind::Error).show(|_| {});
    });
}

// ─── общие файловые помощники ────────────────────────────────────────────────

fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Файл настройки может быть сохранён PowerShell 5.1 с UTF-8 BOM.
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    pc_core::store::repo::write_atomic(path, &bytes)
        .map(|_| ())
        .map_err(|e| format!("Сохранение состояния игрового режима: {e}"))
}

// ─── валидация конфигов игрового режима ──────────────────────────────────────

fn is_valid_task_name(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !t.chars().any(|c| matches!(c, '*' | '?' | '[' | ']' | '\\' | '\r' | '\n'))
}

fn is_valid_py_module(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        && !s.ends_with('.')
        && !s.contains("..")
}

fn is_valid_http_route(s: &str) -> bool {
    s.starts_with('/')
        && !s.starts_with("//")
        && s.len() > 1
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'.' | b'-'))
}

fn validate_standard_targets(t: &Targets) -> Result<(), String> {
    if t.vm_name.trim().is_empty() {
        return Err("В конфиге игрового режима не задано поле vm_name.".into());
    }
    if !is_valid_task_name(&t.task_name) {
        return Err("В конфиге игрового режима некорректное поле task_name.".into());
    }
    if t.pause_file.trim().is_empty() || !t.pause_file.trim().ends_with(".pause") {
        return Err("Поле pause_file должно указывать на файл с расширением .pause.".into());
    }
    if !is_valid_py_module(&t.service_module) {
        return Err("В конфиге игрового режима некорректное поле service_module.".into());
    }
    if t.service_port == 0 {
        return Err("Поле service_port должно быть в диапазоне 1..65535.".into());
    }
    if !is_valid_http_route(&t.health_path) || !is_valid_http_route(&t.shutdown_path) {
        return Err("Поля health_path и shutdown_path должны начинаться с «/» без пробелов.".into());
    }
    if let Some(h) = &t.shutdown_header {
        if h.name.trim().is_empty() || h.name.contains(['\r', '\n', ':']) || h.value.contains(['\r', '\n']) {
            return Err("Некорректный заголовок shutdown_header в конфиге игрового режима.".into());
        }
    }
    Ok(())
}

fn validate_plus_config(cfg: &serde_json::Value) -> Result<(), String> {
    let Some(obj) = cfg.as_object() else {
        return Err("Конфиг «Игровой режим+» должен быть JSON-объектом.".into());
    };
    if let Some(sc) = obj.get("schema") {
        let Some(n) = sc.as_u64() else {
            return Err("Поле schema в конфиге «Игровой режим+» должно быть числом (1 или 2).".into());
        };
        if n != 1 && n != 2 {
            return Err(format!("Неподдерживаемая версия схемы конфига «Игровой режим+»: {n}."));
        }
    }
    if let Some(vms) = obj.get("vms").filter(|v| !v.is_null()) {
        let Some(vo) = vms.as_object() else {
            return Err("Секция vms в конфиге «Игровой режим+» должна быть объектом.".into());
        };
        for key in ["names", "exclude"] {
            if let Some(arr) = vo.get(key).filter(|v| !v.is_null()) {
                let Some(items) = arr.as_array() else {
                    return Err(format!("Поле vms.{key} должно быть массивом строк."));
                };
                if items.iter().any(|x| x.as_str().map(|s| s.trim().is_empty()).unwrap_or(true)) {
                    return Err(format!("Поле vms.{key} должно содержать непустые имена ВМ."));
                }
            }
        }
        for key in ["stop_timeout_sec", "start_timeout_sec", "ready_timeout_sec"] {
            if let Some(v) = vo.get(key).filter(|v| !v.is_null()) {
                let valid = v.as_u64().map(|n| (1..=3600).contains(&n)).unwrap_or(false);
                if !valid {
                    return Err(format!("Поле vms.{key} должно быть целым числом от 1 до 3600."));
                }
            }
        }
    }
    if let Some(dw) = obj.get("docker_wsl").filter(|v| !v.is_null()) {
        let Some(dwo) = dw.as_object() else {
            return Err("Секция docker_wsl в конфиге «Игровой режим+» должна быть объектом.".into());
        };
        if let Some(pn) = dwo.get("process_names").filter(|v| !v.is_null()) {
            let valid = pn.as_array().map(|a| a.iter().all(|x| x.as_str().is_some())).unwrap_or(false);
            if !valid {
                return Err("Поле docker_wsl.process_names должно быть массивом строк.".into());
            }
        }
    }
    if let Some(ps) = obj.get("pause_services").filter(|v| !v.is_null()) {
        let Some(list) = ps.as_array() else {
            return Err("Секция pause_services должна быть массивом.".into());
        };
        for (i, item) in list.iter().enumerate() {
            let Some(o) = item.as_object() else {
                return Err(format!("Элемент pause_services[{i}] должен быть объектом."));
            };
            let label = o.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
            let task_name = o.get("task_name").and_then(|v| v.as_str()).unwrap_or("");
            let pause_file = o.get("pause_file").and_then(|v| v.as_str()).unwrap_or("").trim();
            let module = o.get("service_module").and_then(|v| v.as_str()).unwrap_or("");
            let port = o.get("service_port").and_then(|v| v.as_u64()).unwrap_or(0);
            let health = o.get("health_path").and_then(|v| v.as_str()).unwrap_or("");
            let shutdown = o.get("shutdown_path").and_then(|v| v.as_str()).unwrap_or("");
            if label.is_empty() {
                return Err(format!("В pause_services[{i}] не задано поле label."));
            }
            if !is_valid_task_name(task_name) {
                return Err(format!("В pause_services[{i}] ({label}) некорректное поле task_name."));
            }
            if !pause_file.ends_with(".pause") {
                return Err(format!("В pause_services[{i}] ({label}) pause_file должен оканчиваться на .pause."));
            }
            if !is_valid_py_module(module) {
                return Err(format!("В pause_services[{i}] ({label}) некорректное поле service_module."));
            }
            if port == 0 || port > 65535 {
                return Err(format!("В pause_services[{i}] ({label}) service_port должен быть 1..65535."));
            }
            if !is_valid_http_route(health) || !is_valid_http_route(shutdown) {
                return Err(format!("В pause_services[{i}] ({label}) health_path и shutdown_path должны начинаться с «/»."));
            }
        }
    }
    if let Some(tasks) = obj.get("scheduled_tasks").filter(|v| !v.is_null()) {
        let Some(list) = tasks.as_array() else {
            return Err("Секция scheduled_tasks должна быть массивом.".into());
        };
        for (i, item) in list.iter().enumerate() {
            let Some(o) = item.as_object() else {
                return Err(format!("Элемент scheduled_tasks[{i}] должен быть объектом."));
            };
            let label = o.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
            let tn = o.get("task_name").and_then(|v| v.as_str()).unwrap_or("");
            if label.is_empty() || !is_valid_task_name(tn) {
                return Err(format!("В scheduled_tasks[{i}] требуются корректные поля label и task_name."));
            }
        }
    }
    if let Some(svcs) = obj.get("windows_services").filter(|v| !v.is_null()) {
        let Some(list) = svcs.as_array() else {
            return Err("Секция windows_services должна быть массивом.".into());
        };
        for (i, item) in list.iter().enumerate() {
            let Some(o) = item.as_object() else {
                return Err(format!("Элемент windows_services[{i}] должен быть объектом."));
            };
            let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let label = o.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
            if name.is_empty() || label.is_empty() {
                return Err(format!("В windows_services[{i}] требуются непустые поля name и label."));
            }
        }
    }
    if let Some(apps) = obj.get("apps").filter(|v| !v.is_null()) {
        let Some(list) = apps.as_array() else {
            return Err("Секция apps должна быть массивом.".into());
        };
        for (i, item) in list.iter().enumerate() {
            let Some(o) = item.as_object() else {
                return Err(format!("Элемент apps[{i}] должен быть объектом."));
            };
            let label = o.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
            if label.is_empty() {
                return Err(format!("В apps[{i}] не задано поле label."));
            }
            let has_procs = o
                .get("process_names")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().any(|x| x.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)))
                .unwrap_or(false);
            let has_cmd = o
                .get("cmdline_match")
                .and_then(|v| v.as_str())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let has_extra = o
                .get("extra_cmdline_matches")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().any(|x| x.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)))
                .unwrap_or(false);
            if !has_procs && !has_cmd && !has_extra {
                return Err(format!("В apps[{i}] ({label}) нужно указать process_names или cmdline_match."));
            }
        }
    }
    Ok(())
}

// ─── логика стандартного режима ──────────────────────────────────────────────

trait TargetControl {
    fn snapshot(&self, targets: &Targets) -> Result<Running, String>;
    fn stop_vm(&self, session: &Session) -> Result<(), String>;
    fn stop_service(&self, session: &Session) -> Result<(), String>;
    fn verify_stopped(&self, session: &Session) -> Result<(), String>;
    fn restore_vm(&self, session: &Session) -> Result<(), String>;
    fn ready_vm(&self, session: &Session) -> Result<(), String>;
    fn restore_service(&self, session: &Session) -> Result<(), String>;
    fn show_restore(&self, _session: &Session) {}
}

fn enable(dir: &Path, control: &impl TargetControl) -> Result<(), String> {
    let path = dir.join(SESSION_FILE);
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("Сначала восстанови предыдущий сеанс игрового режима.".into());
    }
    let targets_path = dir.join(TARGETS_FILE);
    let targets: Targets = read(&targets_path)?;
    validate_standard_targets(&targets)?;
    let was_running = control.snapshot(&targets)?;
    let mut session = Session {
        schema: 1,
        id: uuid::Uuid::new_v4().to_string(),
        targets,
        was_running,
        restore_vm: was_running.vm,
        restore_service: false,
    };
    save_json(&path, &session)?;
    let result = (|| -> Result<(), String> {
        if was_running.vm {
            control.stop_vm(&session)?;
        }
        session.restore_service = true;
        save_json(&path, &session)?;
        control.stop_service(&session)?;
        control.verify_stopped(&session)?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(()),
        Err(error) => match restore(&path, control) {
            Ok(()) => Err(error),
            Err(rollback) => Err(format!("{error}\n\nВосстановление: {rollback}")),
        },
    }
}

fn restore(path: &Path, control: &impl TargetControl) -> Result<(), String> {
    let mut session: Session = read(path)?;
    if session.schema != 1 {
        return Err("Неизвестная версия сохранённого состояния игрового режима.".into());
    }
    let mut errors = Vec::new();
    control.show_restore(&session);
    let vm_started = if session.restore_vm {
        match control.restore_vm(&session) {
            Ok(()) => true,
            Err(error) => {
                errors.push(error);
                false
            }
        }
    } else {
        false
    };
    if session.restore_service {
        match control.restore_service(&session) {
            Ok(()) => {
                session.restore_service = false;
                if let Err(error) = save_json(path, &session) {
                    errors.push(error);
                }
            }
            Err(error) => errors.push(error),
        }
    }
    if vm_started {
        match control.ready_vm(&session) {
            Ok(()) => {
                session.restore_vm = false;
                if let Err(error) = save_json(path, &session) {
                    errors.push(error);
                }
            }
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        fs::remove_file(path).map_err(|e| format!("Сброс состояния игрового режима: {e}"))
    } else {
        Err(errors.join("\n"))
    }
}

// ─── логика расширенного режима+ ─────────────────────────────────────────────

trait PlusControl {
    fn snapshot(&self, config: &serde_json::Value) -> Result<PlusSnapshot, String>;
    fn stop_elevated(&self, session: &PlusSession) -> Result<ElevStopOut, String>;
    fn stop_tasks(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn stop_pause_services(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn stop_apps(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn stop_docker_wsl(&self, session: &PlusSession) -> Result<SingleOut, String>;
    fn stop_vms(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn restore_vms(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn restore_elevated(&self, session: &PlusSession) -> Result<ElevRestoreOut, String>;
    fn restore_docker_wsl(&self, session: &PlusSession) -> Result<SingleOut, String>;
    fn restore_pause_services(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn restore_tasks(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn restore_apps(&self, session: &PlusSession, late: bool) -> Result<ItemsOut, String>;
    fn ready_vms(&self, session: &PlusSession) -> Result<ItemsOut, String>;
    fn show_restore(&self, _session: &PlusSession) {}
    fn mark_target(&self, _category: &'static str, _name: &str, _state: &'static str, _detail: Option<String>) {}
}

fn enable_plus(dir: &Path, control: &impl PlusControl) -> Result<(), String> {
    let path = dir.join(SESSION_FILE);
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("Сначала восстанови предыдущий сеанс игрового режима.".into());
    }
    let config_path = dir.join(PLUS_TARGETS_FILE);
    let config: serde_json::Value = read(&config_path)?;
    validate_plus_config(&config)?;
    let snap = control.snapshot(&config)?;
    let mut session = PlusSession {
        schema: 2,
        mode: Mode::Plus,
        id: uuid::Uuid::new_v4().to_string(),
        config,
        vms: snap.vms,
        docker_wsl: snap.docker_wsl,
        pause_services: snap.pause_services,
        scheduled_tasks: snap.scheduled_tasks,
        windows_services: snap.windows_services,
        apps: snap.apps,
    };
    save_json(&path, &session)?;

    // Шаг 1: права администратора (единый UAC до остановки ВМ и приложений).
    // Если пользователь отменил UAC — ничего ещё не тронуто, просто убираем файл сеанса.
    match control.stop_elevated(&session) {
        Ok(out) => {
            if !out.ok {
                let err = out.error.unwrap_or_else(|| "Сбой остановки системных служб.".into());
                let _ = fs::remove_file(&path);
                return Err(err);
            }
            if !out.skipped {
                for item in out.services {
                    if let Some(s) = session.windows_services.iter_mut().find(|x| x.name == item.name) {
                        s.was_running = item.was_running;
                        if item.ok && item.was_running {
                            s.pending_restore = true;
                            control.mark_target("win_service", &s.label, "stopped", None);
                        } else if !item.ok {
                            control.mark_target("win_service", &s.label, "failed", item.error);
                        } else {
                            control.mark_target("win_service", &s.label, "originally_off", None);
                        }
                    }
                }
                for item in out.tasks {
                    if let Some(t) = session.scheduled_tasks.iter_mut().find(|x| x.elevated && x.task_name == item.task_name) {
                        t.found = item.found;
                        t.was_enabled = item.was_enabled;
                        t.was_active = item.was_active;
                        let active = item.was_enabled || item.was_active;
                        if item.ok && active {
                            t.pending_restore = true;
                            control.mark_target("task", &t.label, "stopped", None);
                        } else if !item.ok {
                            control.mark_target("task", &t.label, "failed", item.error);
                        } else {
                            control.mark_target("task", &t.label, "originally_off", None);
                        }
                    }
                }
                for item in out.apps {
                    if let Some(a) = session.apps.iter_mut().find(|x| x.elevated && x.label == item.label) {
                        if item.ok && item.stopped {
                            a.pending_restore = true;
                            control.mark_target("app", &a.label, "stopped", None);
                        } else if !item.ok {
                            control.mark_target("app", &a.label, "failed", item.error);
                        }
                    }
                }
                save_json(&path, &session)?;
            }
        }
        Err(error) => {
            let _ = fs::remove_file(&path);
            if error.contains("UAC_CANCELLED") {
                return Err("Отменено: не выданы права администратора для системных служб.".into());
            }
            return Err(error);
        }
    }

    let result = (|| -> Result<(), String> {
        // Шаг 2: сначала отключаем сторожевые и плановые задачи, чтобы ничего не перезапустилось.
        let tasks_out = control.stop_tasks(&session)?;
        for item in tasks_out.items {
            if let Some(tn) = item.task_name.as_deref() {
                if let Some(t) = session.scheduled_tasks.iter_mut().find(|x| !x.elevated && x.task_name == tn) {
                    if item.touched {
                        t.pending_restore = true;
                        control.mark_target("task", &t.label, "stopped", None);
                    } else if !item.ok {
                        control.mark_target("task", &t.label, "failed", item.error);
                    } else {
                        control.mark_target("task", &t.label, "originally_off", None);
                    }
                }
            }
        }
        save_json(&path, &session)?;

        // Шаг 3: HTTP-службы с файлом паузы (например, освобождающие VRAM).
        // Помечаем pending_restore заранее, чтобы при обрыве пауза обязательно снялась.
        for ps in &mut session.pause_services {
            ps.pending_restore = true;
        }
        save_json(&path, &session)?;
        let pause_out = control.stop_pause_services(&session)?;
        let mut pause_err = None;
        for item in pause_out.items {
            if let Some(lbl) = item.label.as_deref() {
                if !item.ok {
                    control.mark_target("service", lbl, "failed", item.error.clone());
                    if pause_err.is_none() {
                        pause_err = item.error.or_else(|| Some(format!("Не удалось остановить {lbl}.")));
                    }
                } else {
                    let st = if item.state == "originally_off" { "originally_off" } else { "stopped" };
                    control.mark_target("service", lbl, st, None);
                }
            }
        }
        if let Some(e) = pause_err {
            return Err(e);
        }

        // Шаг 4: закрываем GUI-приложения ДО остановки Docker/WSL (чтобы локальные клиенты закрылись чисто).
        let apps_out = control.stop_apps(&session)?;
        for item in apps_out.items {
            if let Some(lbl) = item.label.as_deref() {
                if let Some(a) = session.apps.iter_mut().find(|x| !x.elevated && x.label == lbl) {
                    if item.touched {
                        a.pending_restore = true;
                        control.mark_target("app", &a.label, "stopped", None);
                    } else if !item.ok {
                        control.mark_target("app", &a.label, "failed", item.error);
                    } else {
                        control.mark_target("app", &a.label, "originally_off", None);
                    }
                }
            }
        }
        save_json(&path, &session)?;

        // Шаг 5: Docker Desktop + WSL2.
        if session.docker_wsl.enabled {
            let dw_out = control.stop_docker_wsl(&session)?;
            if dw_out.touched {
                session.docker_wsl.pending_restore = true;
                control.mark_target("docker", "Docker / WSL2", "stopped", None);
            } else if !dw_out.ok {
                control.mark_target("docker", "Docker / WSL2", "failed", dw_out.error.clone());
                return Err(dw_out.error.unwrap_or_else(|| "Не удалось остановить Docker / WSL2.".into()));
            } else {
                control.mark_target("docker", "Docker / WSL2", "originally_off", None);
            }
            save_json(&path, &session)?;
        }

        // Шаг 6: все запущенные ВМ Hyper-V (параллельно, с мягким выключением).
        if session.vms.iter().any(|v| v.was_running) {
            let vms_out = control.stop_vms(&session)?;
            let mut vm_err = None;
            for item in vms_out.items {
                if let Some(name) = item.name.as_deref() {
                    if let Some(v) = session.vms.iter_mut().find(|x| x.name == name) {
                        if item.touched {
                            v.pending_restore = true;
                            control.mark_target("vm", &v.name, "stopped", None);
                        } else if !item.ok {
                            control.mark_target("vm", &v.name, "failed", item.error.clone());
                            if vm_err.is_none() {
                                vm_err = item.error.or_else(|| Some(format!("Не удалось остановить ВМ {name}.")));
                            }
                        }
                    }
                }
            }
            save_json(&path, &session)?;
            if let Some(e) = vm_err {
                return Err(e);
            }
        }

        Ok(())
    })();

    match result {
        Ok(()) => Ok(()),
        Err(error) => match restore_plus(&path, control) {
            Ok(()) => Err(error),
            Err(rollback) => Err(format!("{error}\n\nВосстановление: {rollback}")),
        },
    }
}

fn restore_plus(path: &Path, control: &impl PlusControl) -> Result<(), String> {
    let mut session: PlusSession = read(path)?;
    if session.schema != 2 {
        return Err("Неизвестная версия сохранённого состояния игрового режима+.".into());
    }
    let mut errors = Vec::new();
    control.show_restore(&session);

    // 1. Запускаем ВМ Hyper-V первыми, чтобы гостевые ОС грузились параллельно с остальным.
    let mut started_vms: Vec<String> = Vec::new();
    if session.vms.iter().any(|v| v.pending_restore) {
        match control.restore_vms(&session) {
            Ok(out) => {
                for item in out.items {
                    if let Some(name) = item.name {
                        if item.ok {
                            started_vms.push(name.clone());
                            control.mark_target("vm", &name, "waiting_for_guest", None);
                        } else {
                            let err = item.error.unwrap_or_else(|| format!("Не удалось запустить ВМ {name}."));
                            control.mark_target("vm", &name, "failed", Some(err.clone()));
                            errors.push(err);
                        }
                    }
                }
            }
            Err(error) => errors.push(error),
        }
    }

    // 2. Повышенный пакет: Windows-службы (в обратном порядке) + повышенные задачи и приложения.
    let need_elev = session.windows_services.iter().any(|s| s.pending_restore)
        || session.scheduled_tasks.iter().any(|t| t.elevated && t.pending_restore)
        || session.apps.iter().any(|a| a.elevated && a.pending_restore);
    if need_elev {
        match control.restore_elevated(&session) {
            Ok(out) => {
                if !out.ok {
                    errors.push(out.error.unwrap_or_else(|| "Сбой восстановления системных служб.".into()));
                } else if !out.skipped {
                    for item in out.services {
                        if let Some(name) = item.name.as_deref() {
                            if let Some(s) = session.windows_services.iter_mut().find(|x| x.name == name) {
                                if item.ok {
                                    s.pending_restore = false;
                                    control.mark_target("win_service", &s.label, "restored", None);
                                } else {
                                    let err = item.error.unwrap_or_else(|| format!("Служба {}: сбой запуска.", s.label));
                                    control.mark_target("win_service", &s.label, "failed", Some(err.clone()));
                                    errors.push(err);
                                }
                            }
                        }
                    }
                    for item in out.tasks {
                        if let Some(tn) = item.task_name.as_deref() {
                            if let Some(t) = session.scheduled_tasks.iter_mut().find(|x| x.elevated && x.task_name == tn) {
                                if item.ok {
                                    t.pending_restore = false;
                                    control.mark_target("task", &t.label, "restored", None);
                                } else {
                                    let err = item.error.unwrap_or_else(|| format!("Задача {}: сбой восстановления.", t.label));
                                    control.mark_target("task", &t.label, "failed", Some(err.clone()));
                                    errors.push(err);
                                }
                            }
                        }
                    }
                    for item in out.apps {
                        if let Some(a) = session.apps.iter_mut().find(|x| x.elevated && x.label == item.label) {
                            if item.ok {
                                a.pending_restore = false;
                                control.mark_target("app", &a.label, "restored", None);
                            } else {
                                let err = item.error.unwrap_or_else(|| format!("Приложение {}: сбой запуска.", a.label));
                                control.mark_target("app", &a.label, "failed", Some(err.clone()));
                                errors.push(err);
                            }
                        }
                    }
                    if let Err(e) = save_json(path, &session) {
                        errors.push(e);
                    }
                }
            }
            Err(error) => {
                if error.contains("UAC_CANCELLED") {
                    errors.push("Отменено восстановление системных служб (UAC). Нажми «Повторить восстановление».".into());
                } else {
                    errors.push(error);
                }
            }
        }
    }

    // 3. Docker Desktop (запускаем рано, чтобы контейнеры успели подняться до поздних клиентов).
    if session.docker_wsl.pending_restore {
        match control.restore_docker_wsl(&session) {
            Ok(out) => {
                if out.ok {
                    session.docker_wsl.pending_restore = false;
                    control.mark_target("docker", "Docker / WSL2", "restored", None);
                    if let Err(e) = save_json(path, &session) {
                        errors.push(e);
                    }
                } else {
                    let err = out.error.unwrap_or_else(|| "Не удалось запустить Docker Desktop.".into());
                    control.mark_target("docker", "Docker / WSL2", "failed", Some(err.clone()));
                    errors.push(err);
                }
            }
            Err(error) => {
                control.mark_target("docker", "Docker / WSL2", "failed", Some(error.clone()));
                errors.push(error);
            }
        }
    }

    // 4. HTTP-службы с файлом паузы.
    if session.pause_services.iter().any(|p| p.pending_restore) {
        match control.restore_pause_services(&session) {
            Ok(out) => {
                for item in out.items {
                    if let Some(lbl) = item.label.as_deref() {
                        if let Some(ps) = session.pause_services.iter_mut().find(|x| x.label == lbl) {
                            if item.ok {
                                ps.pending_restore = false;
                                let st = if ps.was_running { "service_ready" } else { "originally_off" };
                                control.mark_target("service", &ps.label, st, None);
                            } else {
                                let err = item.error.unwrap_or_else(|| format!("Служба {}: не ответила после запуска.", ps.label));
                                control.mark_target("service", &ps.label, "failed", Some(err.clone()));
                                errors.push(err);
                            }
                        }
                    }
                }
                if let Err(e) = save_json(path, &session) {
                    errors.push(e);
                }
            }
            Err(error) => errors.push(error),
        }
    }

    // 5. Обычные задачи Планировщика (включаем и запускаем активные).
    if session.scheduled_tasks.iter().any(|t| !t.elevated && t.pending_restore) {
        match control.restore_tasks(&session) {
            Ok(out) => {
                for item in out.items {
                    if let Some(tn) = item.task_name.as_deref() {
                        if let Some(t) = session.scheduled_tasks.iter_mut().find(|x| !x.elevated && x.task_name == tn) {
                            if item.ok {
                                t.pending_restore = false;
                                control.mark_target("task", &t.label, "restored", None);
                            } else {
                                let err = item.error.unwrap_or_else(|| format!("Задача {}: сбой восстановления.", t.label));
                                control.mark_target("task", &t.label, "failed", Some(err.clone()));
                                errors.push(err);
                            }
                        }
                    }
                }
                if let Err(e) = save_json(path, &session) {
                    errors.push(e);
                }
            }
            Err(error) => errors.push(error),
        }
    }

    // 6. Обычные GUI-приложения (кроме тех, что ждут Docker).
    if session.apps.iter().any(|a| !a.elevated && !a.restore_late && a.pending_restore) {
        match control.restore_apps(&session, false) {
            Ok(out) => {
                for item in out.items {
                    if let Some(lbl) = item.label.as_deref() {
                        if let Some(a) = session.apps.iter_mut().find(|x| !x.elevated && !x.restore_late && x.label == lbl) {
                            if item.ok {
                                a.pending_restore = false;
                                control.mark_target("app", &a.label, "restored", None);
                            } else {
                                let err = item.error.unwrap_or_else(|| format!("Приложение {}: сбой запуска.", a.label));
                                control.mark_target("app", &a.label, "failed", Some(err.clone()));
                                errors.push(err);
                            }
                        }
                    }
                }
                if let Err(e) = save_json(path, &session) {
                    errors.push(e);
                }
            }
            Err(error) => errors.push(error),
        }
    }

    // 7. Ждём Heartbeat от запущенных ВМ Hyper-V.
    if !started_vms.is_empty() {
        match control.ready_vms(&session) {
            Ok(out) => {
                for item in out.items {
                    if let Some(name) = item.name.as_deref() {
                        if let Some(v) = session.vms.iter_mut().find(|x| x.name == name) {
                            if item.ok {
                                v.pending_restore = false;
                                control.mark_target("vm", &v.name, "guest_ready", None);
                            } else {
                                let err = item.error.unwrap_or_else(|| format!("ВМ {name}: гостевая ОС не подтвердила готовность."));
                                control.mark_target("vm", &v.name, "failed", Some(err.clone()));
                                errors.push(err);
                            }
                        }
                    }
                }
                if let Err(e) = save_json(path, &session) {
                    errors.push(e);
                }
            }
            Err(error) => errors.push(error),
        }
    }

    // 8. Поздние клиенты (зависящие от Docker/контейнеров).
    if session.apps.iter().any(|a| !a.elevated && a.restore_late && a.pending_restore) {
        match control.restore_apps(&session, true) {
            Ok(out) => {
                for item in out.items {
                    if let Some(lbl) = item.label.as_deref() {
                        if let Some(a) = session.apps.iter_mut().find(|x| !x.elevated && x.restore_late && x.label == lbl) {
                            if item.ok {
                                a.pending_restore = false;
                                control.mark_target("app", &a.label, "restored", None);
                            } else {
                                let err = item.error.unwrap_or_else(|| format!("Приложение {}: сбой запуска.", a.label));
                                control.mark_target("app", &a.label, "failed", Some(err.clone()));
                                errors.push(err);
                            }
                        }
                    }
                }
                if let Err(e) = save_json(path, &session) {
                    errors.push(e);
                }
            }
            Err(error) => errors.push(error),
        }
    }

    if errors.is_empty() {
        fs::remove_file(path).map_err(|e| format!("Сброс состояния игрового режима+: {e}"))
    } else {
        Err(errors.join("\n"))
    }
}

// ─── PowerShell runner ───────────────────────────────────────────────────────

struct TempScript(PathBuf);

impl Drop for TempScript {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn action_timeout_sec(action: &str) -> u64 {
    match action {
        "snapshot" => 45,
        "stop_elevated" | "restore_elevated" => 180,
        "stop_vm" | "stop_vms" | "ready_vm" | "ready_vms" => 240,
        _ => 120,
    }
}

fn record_step(app: &AppHandle, step: &str, started: Instant, ok: bool, error: Option<String>) {
    if let Some(st) = app.try_state::<GameMode>() {
        st.targets.lock().unwrap().steps.push(StepTiming {
            step: step.to_string(),
            ms: started.elapsed().as_millis() as u64,
            ok,
            error,
        });
        publish(app);
    }
}

fn run_ps<T: DeserializeOwned>(script_src: &str, input: serde_json::Value, timeout_sec: u64) -> Result<T, String> {
    let ps = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Каталог Windows недоступен.")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script: Vec<u8> = script_src.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = BASE64_STANDARD.encode(&script);
    let _temp_guard;
    let mut cmd = Command::new(ps);
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive"]);
    if encoded.len() <= 20_000 {
        _temp_guard = None;
        cmd.args(["-EncodedCommand", &encoded]);
    } else {
        // Большой скрипт не влезает в 32 КБ командной строки CreateProcess — передаём через временный .ps1 с UTF-8 BOM.
        let tmp = std::env::temp_dir().join(format!("pc-gm-{}.ps1", uuid::Uuid::new_v4()));
        let mut bytes = Vec::with_capacity(3 + script_src.len());
        bytes.extend_from_slice(b"\xef\xbb\xbf");
        bytes.extend_from_slice(script_src.as_bytes());
        fs::write(&tmp, &bytes).map_err(|e| format!("Временный скрипт игрового режима: {e}"))?;
        let path_arg = tmp.to_string_lossy().into_owned();
        _temp_guard = Some(TempScript(tmp));
        cmd.args(["-ExecutionPolicy", "Bypass", "-File", &path_arg]);
    }
    let mut child = cmd
        .env("PC_GAME_MODE_INPUT", input.to_string())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Запуск PowerShell: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = stdout_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = stderr_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(timeout_sec.max(5));
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_reader.join();
                    let _ = err_reader.join();
                    return Err(format!("Превышен таймаут шага ({timeout_sec} с)."));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("Ожидание PowerShell: {e}")),
        }
    };

    let stdout_bytes = out_reader.join().unwrap_or_default();
    let stderr_bytes = err_reader.join().unwrap_or_default();
    let out = String::from_utf8_lossy(&stdout_bytes);
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let message = if out.trim().is_empty() { stderr.trim() } else { out.trim() };
        return Err(format!("Сбой переключения: {message}"));
    }
    serde_json::from_str(out.trim()).map_err(|e| format!("Ответ игрового режима: {e}"))
}

// ─── WindowsTargets (стандартный режим) ──────────────────────────────────────

struct WindowsTargets<'a>(&'a AppHandle);

impl WindowsTargets<'_> {
    fn set_target(&self, vm: bool, name: &str, status: &'static str, detail: Option<String>) {
        let state = self.0.state::<GameMode>();
        let mut targets = state.targets.lock().unwrap();
        let tv = TargetView {
            name: name.into(),
            category: if vm { "vm" } else { "service" },
            state: status,
            detail,
        };
        if vm {
            targets.vm = Some(tv.clone());
        } else {
            targets.service = Some(tv.clone());
        }
        targets.targets = [targets.vm.clone(), targets.service.clone()].into_iter().flatten().collect();
        drop(targets);
        publish(self.0);
    }

    fn step(&self, action: &str, session: &Session, vm: bool, pending: &'static str, done: &'static str) -> Result<(), String> {
        let name = if vm { &session.targets.vm_name } else { &session.targets.task_name };
        self.set_target(vm, name, pending, None);
        let t0 = Instant::now();
        let result = run_step(action, &session.targets, Some(session));
        record_step(self.0, action, t0, result.is_ok(), result.as_ref().err().cloned());
        match &result {
            Ok(()) => self.set_target(vm, name, done, None),
            Err(error) => self.set_target(vm, name, "failed", Some(error.clone())),
        }
        result
    }
}

fn run_step<T: DeserializeOwned>(
    action: &str,
    targets: &Targets,
    session: Option<&Session>,
) -> Result<T, String> {
    run_ps(ADAPTER, serde_json::json!({ "action": action, "targets": targets, "session": session }), action_timeout_sec(action))
}

impl TargetControl for WindowsTargets<'_> {
    fn snapshot(&self, targets: &Targets) -> Result<Running, String> {
        let running: Running = run_step("snapshot", targets, None)?;
        self.set_target(true, &targets.vm_name, if running.vm { "waiting" } else { "originally_off" }, None);
        self.set_target(false, &targets.task_name, if running.service { "waiting" } else { "originally_off" }, None);
        Ok(running)
    }
    fn stop_vm(&self, session: &Session) -> Result<(), String> {
        self.step("stop_vm", session, true, "stopping", "stopped")
    }
    fn stop_service(&self, session: &Session) -> Result<(), String> {
        let done = if session.was_running.service { "stopped" } else { "originally_off" };
        self.step("stop_service", session, false, "stopping", done)
    }
    fn verify_stopped(&self, session: &Session) -> Result<(), String> {
        run_step("verify_stopped", &session.targets, Some(session))
    }
    fn restore_vm(&self, session: &Session) -> Result<(), String> {
        self.step("restore_vm", session, true, "starting", "waiting_for_guest")
    }
    fn ready_vm(&self, session: &Session) -> Result<(), String> {
        self.step("ready_vm", session, true, "waiting_for_guest", "guest_ready")
    }
    fn restore_service(&self, session: &Session) -> Result<(), String> {
        let done = if session.was_running.service { "service_ready" } else { "originally_off" };
        self.step("restore_service", session, false, "starting", done)
    }
    fn show_restore(&self, session: &Session) {
        let vm = if session.restore_vm { "waiting" } else if session.was_running.vm { "restored_earlier" } else { "originally_off" };
        let service = if session.restore_service { "waiting" } else if session.was_running.service { "restored_earlier" } else { "originally_off" };
        self.set_target(true, &session.targets.vm_name, vm, None);
        self.set_target(false, &session.targets.task_name, service, None);
    }
}

// ─── WindowsPlusTargets (расширенный режим+) ─────────────────────────────────

struct WindowsPlusTargets<'a>(&'a AppHandle);

impl WindowsPlusTargets<'_> {
    fn replace_targets(&self, list: Vec<TargetView>) {
        let state = self.0.state::<GameMode>();
        let mut g = state.targets.lock().unwrap();
        g.vm = None;
        g.service = None;
        g.targets = list;
        drop(g);
        publish(self.0);
    }

    fn update_target(&self, category: &'static str, name: &str, status: &'static str, detail: Option<String>) {
        let state = self.0.state::<GameMode>();
        let mut g = state.targets.lock().unwrap();
        if let Some(existing) = g.targets.iter_mut().find(|t| t.category == category && t.name == name) {
            existing.state = status;
            existing.detail = detail;
        } else {
            g.targets.push(TargetView { name: name.into(), category, state: status, detail });
        }
        drop(g);
        publish(self.0);
    }

    fn set_group_state(&self, category: &'static str, names: &[&str], status: &'static str) {
        let state = self.0.state::<GameMode>();
        let mut g = state.targets.lock().unwrap();
        for name in names {
            if let Some(existing) = g.targets.iter_mut().find(|t| t.category == category && t.name == *name) {
                existing.state = status;
                existing.detail = None;
            }
        }
        drop(g);
        publish(self.0);
    }
}

fn run_plus<T: DeserializeOwned>(
    action: &str,
    config: &serde_json::Value,
    session: Option<&PlusSession>,
    late: bool,
) -> Result<T, String> {
    run_ps(
        PLUS_ADAPTER,
        serde_json::json!({ "action": action, "config": config, "session": session, "late": late }),
        action_timeout_sec(action),
    )
}

fn snapshot_to_views(snap: &PlusSnapshot) -> Vec<TargetView> {
    let mut list = Vec::new();
    for v in &snap.vms {
        list.push(TargetView {
            name: v.name.clone(),
            category: "vm",
            state: if v.was_running { "waiting" } else { "originally_off" },
            detail: None,
        });
    }
    if snap.docker_wsl.enabled {
        let active = snap.docker_wsl.docker_was_running || snap.docker_wsl.wsl_was_running;
        list.push(TargetView {
            name: "Docker / WSL2".into(),
            category: "docker",
            state: if active { "waiting" } else { "originally_off" },
            detail: None,
        });
    }
    for ps in &snap.pause_services {
        list.push(TargetView {
            name: ps.label.clone(),
            category: "service",
            state: if ps.was_running { "waiting" } else { "originally_off" },
            detail: None,
        });
    }
    for ws in &snap.windows_services {
        list.push(TargetView {
            name: ws.label.clone(),
            category: "win_service",
            state: if ws.was_running { "waiting" } else { "originally_off" },
            detail: None,
        });
    }
    for t in &snap.scheduled_tasks {
        let active = t.was_enabled || t.was_active;
        list.push(TargetView {
            name: t.label.clone(),
            category: "task",
            state: if active { "waiting" } else { "originally_off" },
            detail: None,
        });
    }
    for a in &snap.apps {
        list.push(TargetView {
            name: a.label.clone(),
            category: "app",
            state: if a.was_running { "waiting" } else { "originally_off" },
            detail: None,
        });
    }
    list
}

impl PlusControl for WindowsPlusTargets<'_> {
    fn snapshot(&self, config: &serde_json::Value) -> Result<PlusSnapshot, String> {
        let t0 = Instant::now();
        let res: Result<PlusSnapshot, String> = run_plus("snapshot", config, None, false);
        record_step(self.0, "snapshot", t0, res.is_ok(), res.as_ref().err().cloned());
        let snap = res?;
        self.replace_targets(snapshot_to_views(&snap));
        Ok(snap)
    }

    fn stop_elevated(&self, session: &PlusSession) -> Result<ElevStopOut, String> {
        let svcs: Vec<&str> = session.windows_services.iter().filter(|s| s.was_running).map(|s| s.label.as_str()).collect();
        let tasks: Vec<&str> = session.scheduled_tasks.iter().filter(|t| t.elevated && (t.was_enabled || t.was_active)).map(|t| t.label.as_str()).collect();
        let apps: Vec<&str> = session.apps.iter().filter(|a| a.elevated && a.was_running).map(|a| a.label.as_str()).collect();
        self.set_group_state("win_service", &svcs, "stopping");
        self.set_group_state("task", &tasks, "stopping");
        self.set_group_state("app", &apps, "stopping");
        let t0 = Instant::now();
        let res = run_plus("stop_elevated", &session.config, Some(session), false);
        record_step(self.0, "stop_elevated", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn stop_tasks(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.scheduled_tasks.iter().filter(|t| !t.elevated && (t.was_enabled || t.was_active)).map(|t| t.label.as_str()).collect();
        self.set_group_state("task", &names, "stopping");
        let t0 = Instant::now();
        let res = run_plus("stop_tasks", &session.config, Some(session), false);
        record_step(self.0, "stop_tasks", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn stop_pause_services(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.pause_services.iter().map(|p| p.label.as_str()).collect();
        self.set_group_state("service", &names, "stopping");
        let t0 = Instant::now();
        let res = run_plus("stop_pause_services", &session.config, Some(session), false);
        record_step(self.0, "stop_pause_services", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn stop_apps(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.apps.iter().filter(|a| !a.elevated && a.was_running).map(|a| a.label.as_str()).collect();
        self.set_group_state("app", &names, "stopping");
        let t0 = Instant::now();
        let res = run_plus("stop_apps", &session.config, Some(session), false);
        record_step(self.0, "stop_apps", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn stop_docker_wsl(&self, session: &PlusSession) -> Result<SingleOut, String> {
        if session.docker_wsl.docker_was_running || session.docker_wsl.wsl_was_running {
            self.update_target("docker", "Docker / WSL2", "stopping", None);
        }
        let t0 = Instant::now();
        let res = run_plus("stop_docker_wsl", &session.config, Some(session), false);
        record_step(self.0, "stop_docker_wsl", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn stop_vms(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.vms.iter().filter(|v| v.was_running).map(|v| v.name.as_str()).collect();
        self.set_group_state("vm", &names, "stopping");
        let t0 = Instant::now();
        let res = run_plus("stop_vms", &session.config, Some(session), false);
        record_step(self.0, "stop_vms", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn restore_vms(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.vms.iter().filter(|v| v.pending_restore).map(|v| v.name.as_str()).collect();
        self.set_group_state("vm", &names, "starting");
        let t0 = Instant::now();
        let res = run_plus("restore_vms", &session.config, Some(session), false);
        record_step(self.0, "restore_vms", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn restore_elevated(&self, session: &PlusSession) -> Result<ElevRestoreOut, String> {
        let svcs: Vec<&str> = session.windows_services.iter().filter(|s| s.pending_restore).map(|s| s.label.as_str()).collect();
        let tasks: Vec<&str> = session.scheduled_tasks.iter().filter(|t| t.elevated && t.pending_restore).map(|t| t.label.as_str()).collect();
        let apps: Vec<&str> = session.apps.iter().filter(|a| a.elevated && a.pending_restore).map(|a| a.label.as_str()).collect();
        self.set_group_state("win_service", &svcs, "starting");
        self.set_group_state("task", &tasks, "starting");
        self.set_group_state("app", &apps, "starting");
        let t0 = Instant::now();
        let res = run_plus("restore_elevated", &session.config, Some(session), false);
        record_step(self.0, "restore_elevated", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn restore_docker_wsl(&self, session: &PlusSession) -> Result<SingleOut, String> {
        self.update_target("docker", "Docker / WSL2", "starting", None);
        let t0 = Instant::now();
        let res = run_plus("restore_docker_wsl", &session.config, Some(session), false);
        record_step(self.0, "restore_docker_wsl", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn restore_pause_services(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.pause_services.iter().filter(|p| p.pending_restore).map(|p| p.label.as_str()).collect();
        self.set_group_state("service", &names, "starting");
        let t0 = Instant::now();
        let res = run_plus("restore_pause_services", &session.config, Some(session), false);
        record_step(self.0, "restore_pause_services", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn restore_tasks(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session.scheduled_tasks.iter().filter(|t| !t.elevated && t.pending_restore).map(|t| t.label.as_str()).collect();
        self.set_group_state("task", &names, "starting");
        let t0 = Instant::now();
        let res = run_plus("restore_tasks", &session.config, Some(session), false);
        record_step(self.0, "restore_tasks", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn restore_apps(&self, session: &PlusSession, late: bool) -> Result<ItemsOut, String> {
        let names: Vec<&str> = session
            .apps
            .iter()
            .filter(|a| !a.elevated && a.restore_late == late && a.pending_restore)
            .map(|a| a.label.as_str())
            .collect();
        self.set_group_state("app", &names, "starting");
        let t0 = Instant::now();
        let res = run_plus("restore_apps", &session.config, Some(session), late);
        record_step(self.0, if late { "restore_apps_late" } else { "restore_apps" }, t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn ready_vms(&self, session: &PlusSession) -> Result<ItemsOut, String> {
        let t0 = Instant::now();
        let res = run_plus("ready_vms", &session.config, Some(session), false);
        record_step(self.0, "ready_vms", t0, res.is_ok(), res.as_ref().err().cloned());
        res
    }

    fn show_restore(&self, session: &PlusSession) {
        let mut list = Vec::new();
        for v in &session.vms {
            let st = if v.pending_restore { "waiting" } else if v.was_running { "restored_earlier" } else { "originally_off" };
            list.push(TargetView { name: v.name.clone(), category: "vm", state: st, detail: None });
        }
        if session.docker_wsl.enabled {
            let active = session.docker_wsl.docker_was_running || session.docker_wsl.wsl_was_running;
            let st = if session.docker_wsl.pending_restore { "waiting" } else if active { "restored_earlier" } else { "originally_off" };
            list.push(TargetView { name: "Docker / WSL2".into(), category: "docker", state: st, detail: None });
        }
        for ps in &session.pause_services {
            let st = if ps.pending_restore { "waiting" } else if ps.was_running { "restored_earlier" } else { "originally_off" };
            list.push(TargetView { name: ps.label.clone(), category: "service", state: st, detail: None });
        }
        for ws in &session.windows_services {
            let st = if ws.pending_restore { "waiting" } else if ws.was_running { "restored_earlier" } else { "originally_off" };
            list.push(TargetView { name: ws.label.clone(), category: "win_service", state: st, detail: None });
        }
        for t in &session.scheduled_tasks {
            let active = t.was_enabled || t.was_active;
            let st = if t.pending_restore { "waiting" } else if active { "restored_earlier" } else { "originally_off" };
            list.push(TargetView { name: t.label.clone(), category: "task", state: st, detail: None });
        }
        for a in &session.apps {
            let st = if a.pending_restore { "waiting" } else if a.was_running { "restored_earlier" } else { "originally_off" };
            list.push(TargetView { name: a.label.clone(), category: "app", state: st, detail: None });
        }
        self.replace_targets(list);
    }

    fn mark_target(&self, category: &'static str, name: &str, state: &'static str, detail: Option<String>) {
        self.update_target(category, name, state, detail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fixture {
        dir: tempfile::TempDir,
        original: Running,
        fail_stop_service: bool,
        fail_restore_vm: Cell<bool>,
        fail_guest_ready: Cell<bool>,
        calls: RefCell<Vec<&'static str>>,
    }

    impl Fixture {
        fn new(vm: bool, service: bool) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let targets = Targets {
                vm_name: "VM".into(),
                task_name: "Task".into(),
                pause_file: "C:/Test/service.pause".into(),
                service_module: "example.server".into(),
                service_port: 1,
                health_path: "/health".into(),
                shutdown_path: "/shutdown".into(),
                shutdown_header: None,
            };
            fs::write(dir.path().join(TARGETS_FILE), serde_json::to_vec(&targets).unwrap()).unwrap();
            Self {
                dir,
                original: Running { vm, service },
                fail_stop_service: false,
                fail_restore_vm: Cell::new(false),
                fail_guest_ready: Cell::new(false),
                calls: RefCell::new(Vec::new()),
            }
        }

        fn session_path(&self) -> PathBuf {
            self.dir.path().join(SESSION_FILE)
        }
    }

    impl TargetControl for Fixture {
        fn snapshot(&self, _: &Targets) -> Result<Running, String> {
            Ok(self.original)
        }
        fn stop_vm(&self, session: &Session) -> Result<(), String> {
            let saved: Session = read(&self.session_path()).unwrap();
            assert_eq!(saved.id, session.id);
            assert!(saved.restore_vm && !saved.restore_service);
            self.calls.borrow_mut().push("stop VM");
            Ok(())
        }
        fn stop_service(&self, _: &Session) -> Result<(), String> {
            let saved: Session = read(&self.session_path()).unwrap();
            assert!(saved.restore_service);
            self.calls.borrow_mut().push("pause service");
            if self.fail_stop_service { Err("shutdown failure".into()) } else { Ok(()) }
        }
        fn verify_stopped(&self, _: &Session) -> Result<(), String> {
            self.calls.borrow_mut().push("verify");
            Ok(())
        }
        fn restore_vm(&self, session: &Session) -> Result<(), String> {
            assert!(session.was_running.vm);
            self.calls.borrow_mut().push("start VM");
            if self.fail_restore_vm.get() { Err("VM failure".into()) } else { Ok(()) }
        }
        fn restore_service(&self, session: &Session) -> Result<(), String> {
            let action = if session.was_running.service { "start service" } else { "clear pause" };
            self.calls.borrow_mut().push(action);
            Ok(())
        }
        fn ready_vm(&self, _: &Session) -> Result<(), String> {
            if self.fail_guest_ready.get() { Err("guest not ready".into()) } else { Ok(()) }
        }
    }

    #[test]
    fn restores_only_targets_running_at_entry() {
        for (vm, service) in [(false, false), (false, true), (true, false), (true, true)] {
            let fixture = Fixture::new(vm, service);
            enable(fixture.dir.path(), &fixture).unwrap();
            restore(&fixture.session_path(), &fixture).unwrap();
            let calls = fixture.calls.borrow();
            let mut expected = Vec::new();
            if vm { expected.push("stop VM"); }
            expected.extend(["pause service", "verify"]);
            if vm { expected.push("start VM"); }
            expected.push(if service { "start service" } else { "clear pause" });
            assert_eq!(*calls, expected);
            assert!(!fixture.session_path().exists());
        }
    }

    #[test]
    fn partial_activation_is_rolled_back() {
        let mut fixture = Fixture::new(true, true);
        fixture.fail_stop_service = true;
        assert_eq!(enable(fixture.dir.path(), &fixture), Err("shutdown failure".into()));
        assert_eq!(*fixture.calls.borrow(), ["stop VM", "pause service", "start VM", "start service"]);
        assert!(!fixture.session_path().exists());
    }

    #[test]
    fn a_retry_resumes_only_the_unfinished_restore() {
        let fixture = Fixture::new(true, true);
        enable(fixture.dir.path(), &fixture).unwrap();
        fixture.fail_restore_vm.set(true);
        assert_eq!(restore(&fixture.session_path(), &fixture), Err("VM failure".into()));
        fixture.calls.borrow_mut().clear();
        fixture.fail_restore_vm.set(false);
        restore(&fixture.session_path(), &fixture).unwrap();
        assert_eq!(*fixture.calls.borrow(), ["start VM"]);
    }

    #[test]
    fn a_started_vm_stays_pending_until_the_guest_answers() {
        let fixture = Fixture::new(true, true);
        enable(fixture.dir.path(), &fixture).unwrap();
        fixture.fail_guest_ready.set(true);
        assert_eq!(restore(&fixture.session_path(), &fixture), Err("guest not ready".into()));
        let session: Session = read(&fixture.session_path()).unwrap();
        assert!(session.restore_vm);
        assert!(!session.restore_service);
        fixture.fail_guest_ready.set(false);
        fixture.calls.borrow_mut().clear();
        restore(&fixture.session_path(), &fixture).unwrap();
        assert_eq!(*fixture.calls.borrow(), ["start VM"]);
        assert!(!fixture.session_path().exists());
    }

    // ─── тесты расширенного режима+ ──────────────────────────────────────────

    struct PlusFixture {
        dir: tempfile::TempDir,
        snap: PlusSnapshot,
        uac_cancel_on_stop: bool,
        fail_stop_vms: bool,
        fail_restore_docker: Cell<bool>,
        fail_ready_vm_b: Cell<bool>,
        calls: RefCell<Vec<String>>,
    }

    impl PlusFixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(PLUS_TARGETS_FILE), br#"{"schema":1}"#).unwrap();
            let snap = PlusSnapshot {
                vms: vec![
                    PlusVmState { name: "VM-A".into(), was_running: true, pending_restore: false, stop_timeout_sec: 90, start_timeout_sec: 30, ready_timeout_sec: 120 },
                    PlusVmState { name: "VM-B".into(), was_running: true, pending_restore: false, stop_timeout_sec: 90, start_timeout_sec: 30, ready_timeout_sec: 120 },
                ],
                docker_wsl: PlusDockerWslState { enabled: true, docker_was_running: true, wsl_was_running: true, pending_restore: false },
                pause_services: vec![PlusPauseServiceState { label: "Svc1".into(), was_running: true, pending_restore: false }],
                scheduled_tasks: vec![
                    PlusTaskState { label: "TaskUser".into(), task_name: "TaskUser".into(), task_path: "\\".into(), elevated: false, found: true, was_enabled: true, was_active: true, pending_restore: false },
                    PlusTaskState { label: "TaskAdmin".into(), task_name: "TaskAdmin".into(), task_path: "\\".into(), elevated: true, found: true, was_enabled: true, was_active: true, pending_restore: false },
                ],
                windows_services: vec![
                    PlusWinServiceState { name: "DbSvc".into(), label: "DB".into(), found: true, was_running: true, pending_restore: false },
                    PlusWinServiceState { name: "OffSvc".into(), label: "Off".into(), found: true, was_running: false, pending_restore: false },
                ],
                apps: vec![
                    PlusAppState { label: "Chat".into(), elevated: false, restore_late: false, was_running: true, captured_exe: Some("C:/chat.exe".into()), pending_restore: false },
                    PlusAppState { label: "DockerClient".into(), elevated: false, restore_late: true, was_running: true, captured_exe: Some("C:/client.exe".into()), pending_restore: false },
                    PlusAppState { label: "ClosedApp".into(), elevated: false, restore_late: false, was_running: false, captured_exe: None, pending_restore: false },
                ],
            };
            Self {
                dir,
                snap,
                uac_cancel_on_stop: false,
                fail_stop_vms: false,
                fail_restore_docker: Cell::new(false),
                fail_ready_vm_b: Cell::new(false),
                calls: RefCell::new(Vec::new()),
            }
        }

        fn session_path(&self) -> PathBuf {
            self.dir.path().join(SESSION_FILE)
        }
    }

    impl PlusControl for PlusFixture {
        fn snapshot(&self, _: &serde_json::Value) -> Result<PlusSnapshot, String> {
            self.calls.borrow_mut().push("snapshot".into());
            Ok(self.snap.clone())
        }
        fn stop_elevated(&self, _: &PlusSession) -> Result<ElevStopOut, String> {
            self.calls.borrow_mut().push("stop_elevated".into());
            if self.uac_cancel_on_stop {
                return Err("Сбой переключения: UAC_CANCELLED".into());
            }
            Ok(ElevStopOut {
                skipped: false,
                ok: true,
                error: None,
                services: vec![ElevSvcStopItem { name: "DbSvc".into(), label: "DB".into(), was_running: true, ok: true, error: None }],
                tasks: vec![ElevTaskStopItem { task_name: "TaskAdmin".into(), label: "TaskAdmin".into(), found: true, was_enabled: true, was_active: true, ok: true, error: None }],
                apps: vec![],
            })
        }
        fn stop_tasks(&self, _: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("stop_tasks".into());
            Ok(ItemsOut {
                items: vec![StepItemOut { task_name: Some("TaskUser".into()), label: Some("TaskUser".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() }],
            })
        }
        fn stop_pause_services(&self, _: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("stop_pause".into());
            Ok(ItemsOut {
                items: vec![StepItemOut { label: Some("Svc1".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() }],
            })
        }
        fn stop_apps(&self, _: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("stop_apps".into());
            Ok(ItemsOut {
                items: vec![
                    StepItemOut { label: Some("Chat".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() },
                    StepItemOut { label: Some("DockerClient".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() },
                    StepItemOut { label: Some("ClosedApp".into()), state: "originally_off".into(), ok: true, error: None, touched: false, ..Default::default() },
                ],
            })
        }
        fn stop_docker_wsl(&self, _: &PlusSession) -> Result<SingleOut, String> {
            self.calls.borrow_mut().push("stop_docker".into());
            Ok(SingleOut { ok: true, error: None, touched: true })
        }
        fn stop_vms(&self, _: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("stop_vms".into());
            if self.fail_stop_vms {
                return Ok(ItemsOut {
                    items: vec![
                        StepItemOut { name: Some("VM-A".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() },
                        StepItemOut { name: Some("VM-B".into()), state: "failed".into(), ok: false, error: Some("VM-B stuck".into()), touched: false, ..Default::default() },
                    ],
                });
            }
            Ok(ItemsOut {
                items: vec![
                    StepItemOut { name: Some("VM-A".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() },
                    StepItemOut { name: Some("VM-B".into()), state: "stopped".into(), ok: true, error: None, touched: true, ..Default::default() },
                ],
            })
        }
        fn restore_vms(&self, session: &PlusSession) -> Result<ItemsOut, String> {
            let names: Vec<String> = session.vms.iter().filter(|v| v.pending_restore).map(|v| v.name.clone()).collect();
            self.calls.borrow_mut().push(format!("restore_vms:{}", names.join(",")));
            Ok(ItemsOut {
                items: names.into_iter().map(|n| StepItemOut { name: Some(n), state: "waiting_for_guest".into(), ok: true, error: None, touched: false, ..Default::default() }).collect(),
            })
        }
        fn restore_elevated(&self, session: &PlusSession) -> Result<ElevRestoreOut, String> {
            self.calls.borrow_mut().push("restore_elevated".into());
            Ok(ElevRestoreOut {
                skipped: false,
                ok: true,
                error: None,
                services: session.windows_services.iter().filter(|s| s.pending_restore).map(|s| ElevRestoreItem { name: Some(s.name.clone()), task_name: None, label: s.label.clone(), ok: true, error: None }).collect(),
                tasks: session.scheduled_tasks.iter().filter(|t| t.elevated && t.pending_restore).map(|t| ElevRestoreItem { name: None, task_name: Some(t.task_name.clone()), label: t.label.clone(), ok: true, error: None }).collect(),
                apps: vec![],
            })
        }
        fn restore_docker_wsl(&self, _: &PlusSession) -> Result<SingleOut, String> {
            self.calls.borrow_mut().push("restore_docker".into());
            if self.fail_restore_docker.get() {
                return Ok(SingleOut { ok: false, error: Some("docker err".into()), touched: false });
            }
            Ok(SingleOut { ok: true, error: None, touched: false })
        }
        fn restore_pause_services(&self, session: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("restore_pause".into());
            Ok(ItemsOut {
                items: session.pause_services.iter().filter(|p| p.pending_restore).map(|p| StepItemOut { label: Some(p.label.clone()), state: "service_ready".into(), ok: true, error: None, touched: false, ..Default::default() }).collect(),
            })
        }
        fn restore_tasks(&self, session: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("restore_tasks".into());
            Ok(ItemsOut {
                items: session.scheduled_tasks.iter().filter(|t| !t.elevated && t.pending_restore).map(|t| StepItemOut { task_name: Some(t.task_name.clone()), label: Some(t.label.clone()), state: "restored".into(), ok: true, error: None, touched: false, ..Default::default() }).collect(),
            })
        }
        fn restore_apps(&self, session: &PlusSession, late: bool) -> Result<ItemsOut, String> {
            let names: Vec<String> = session.apps.iter().filter(|a| !a.elevated && a.restore_late == late && a.pending_restore).map(|a| a.label.clone()).collect();
            self.calls.borrow_mut().push(format!("restore_apps({late}):{}", names.join(",")));
            Ok(ItemsOut {
                items: names.into_iter().map(|l| StepItemOut { label: Some(l), state: "restored".into(), ok: true, error: None, touched: false, ..Default::default() }).collect(),
            })
        }
        fn ready_vms(&self, session: &PlusSession) -> Result<ItemsOut, String> {
            self.calls.borrow_mut().push("ready_vms".into());
            Ok(ItemsOut {
                items: session.vms.iter().filter(|v| v.pending_restore).map(|v| {
                    if v.name == "VM-B" && self.fail_ready_vm_b.get() {
                        StepItemOut { name: Some(v.name.clone()), state: "failed".into(), ok: false, error: Some("VM-B timeout".into()), touched: false, ..Default::default() }
                    } else {
                        StepItemOut { name: Some(v.name.clone()), state: "guest_ready".into(), ok: true, error: None, touched: false, ..Default::default() }
                    }
                }).collect(),
            })
        }
    }

    #[test]
    fn plus_uac_cancel_aborts_cleanly_without_touching_anything() {
        let mut f = PlusFixture::new();
        f.uac_cancel_on_stop = true;
        let err = enable_plus(f.dir.path(), &f).unwrap_err();
        assert!(err.contains("права администратора"));
        assert_eq!(*f.calls.borrow(), vec!["snapshot", "stop_elevated"]);
        assert!(!f.session_path().exists());
    }

    #[test]
    fn plus_full_cycle_orders_docker_before_late_clients_and_cleans_session() {
        let f = PlusFixture::new();
        enable_plus(f.dir.path(), &f).unwrap();
        assert_eq!(detect_session_mode(&f.session_path()), Mode::Plus);
        f.calls.borrow_mut().clear();
        restore_plus(&f.session_path(), &f).unwrap();
        assert_eq!(
            *f.calls.borrow(),
            vec![
                "restore_vms:VM-A,VM-B",
                "restore_elevated",
                "restore_docker",
                "restore_pause",
                "restore_tasks",
                "restore_apps(false):Chat",
                "ready_vms",
                "restore_apps(true):DockerClient",
            ]
        );
        assert!(!f.session_path().exists());
    }

    #[test]
    fn plus_partial_vm_stop_failure_rolls_back_only_stopped_targets() {
        let mut f = PlusFixture::new();
        f.fail_stop_vms = true;
        let err = enable_plus(f.dir.path(), &f).unwrap_err();
        assert_eq!(err, "VM-B stuck");
        // VM-B не остановилась — восстанавливать должны только VM-A.
        assert!(f.calls.borrow().iter().any(|c| c == "restore_vms:VM-A"));
        assert!(!f.session_path().exists());
    }

    #[test]
    fn plus_retry_resumes_only_unfinished_restore_items() {
        let f = PlusFixture::new();
        enable_plus(f.dir.path(), &f).unwrap();
        f.fail_restore_docker.set(true);
        f.fail_ready_vm_b.set(true);
        let err = restore_plus(&f.session_path(), &f).unwrap_err();
        assert!(err.contains("docker err"));
        assert!(err.contains("VM-B timeout"));
        assert!(f.session_path().exists());

        f.calls.borrow_mut().clear();
        f.fail_restore_docker.set(false);
        f.fail_ready_vm_b.set(false);
        restore_plus(&f.session_path(), &f).unwrap();
        // При повторе должны подняться ТОЛЬКО VM-B и Docker; службы/задачи/приложения уже восстановлены.
        assert_eq!(*f.calls.borrow(), vec!["restore_vms:VM-B", "restore_docker", "ready_vms"]);
        assert!(!f.session_path().exists());
    }

    #[test]
    fn validates_standard_and_plus_configs() {
        let mut t = Targets {
            vm_name: "DevVM".into(),
            task_name: "MySvc".into(),
            pause_file: r"C:\Temp\svc.pause".into(),
            service_module: "pkg.server".into(),
            service_port: 8080,
            health_path: "/health".into(),
            shutdown_path: "/shutdown".into(),
            shutdown_header: None,
        };
        assert!(validate_standard_targets(&t).is_ok());
        t.service_port = 0;
        assert!(validate_standard_targets(&t).is_err());
        t.service_port = 8080;
        t.health_path = "health".into();
        assert!(validate_standard_targets(&t).is_err());

        assert!(validate_plus_config(&serde_json::json!({"schema": 2, "vms": {"all_running": true, "exclude": ["TestVM"]}})).is_ok());
        assert!(validate_plus_config(&serde_json::json!({"schema": 99})).is_err());
        assert!(validate_plus_config(&serde_json::json!({"apps": [{"label": "NoMatcher"}]})).is_err());
        assert!(validate_plus_config(&serde_json::json!({"pause_services": [{"label": "S", "task_name": "T", "pause_file": "x.txt", "service_module": "a.b", "service_port": 9000, "health_path": "/h", "shutdown_path": "/s"}]})).is_err());
    }
}

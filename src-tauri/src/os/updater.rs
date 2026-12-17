//! Система обновлений через GitHub Releases (по образцу FastMD и DotaHelper).
//!
//! - Раз в сутки на фоновом потоке (если включена настройка «Проверять обновления»)
//!   выполняется один HTTPS-запрос к `api.github.com/repos/beanbo/projects-control/releases/latest`
//!   через нативный WinHTTP (системный TLS и системный прокси Windows, без телеметрии).
//! - При сетевой ошибке повторная попытка через 1 час.
//! - Найденный релиз запоминается в `<state_dir>\update-state.json` и очищается сразу,
//!   как только текущая версия догнала или превзошла его.
//! - Перед установкой обязательна строгая проверка: официальный URL релиза, размер и SHA-256
//!   (из поля `digest` GitHub API и/или соседнего `.sha256`-файла в том же релизе).
//! - Установка блокируется, если активен Игровой режим, а сам NSIS `/S` запускается через
//!   отдельный фоновый PowerShell-помощник после штатного завершения текущего процесса
//!   с последующим автоматическим перезапуском обновлённого приложения.

use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::modules::CommandError;
use crate::os::game_mode::{self, Phase as GamePhase};
use crate::profile::{self, Identity};

pub const GITHUB_REPO: &str = "beanbo/projects-control";
pub const RELEASES_URL: &str = "https://github.com/beanbo/projects-control/releases/latest";
const API_URL: &str = "https://api.github.com/repos/beanbo/projects-control/releases/latest";

const CHECK_INTERVAL_SECS: i64 = 24 * 3600;
const RETRY_INTERVAL_SECS: i64 = 3600;
const INITIAL_DELAY_SECS: u64 = 15;
const TICK_INTERVAL_SECS: u64 = 3600;

const MAX_API_BYTES: usize = 2 * 1024 * 1024;
const MAX_SHA_BYTES: usize = 4096;
const MAX_INSTALLER_BYTES: u64 = 160 * 1024 * 1024;
const MIN_INSTALLER_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    Idle,
    Checking,
    Latest,
    Available,
    Downloading,
    Verifying,
    Installing,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundRelease {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub download_url: String,
    pub sha256_url: Option<String>,
    pub digest: Option<String>,
    pub asset_name: String,
    pub asset_bytes: u64,
    pub notes: String,
}

impl FoundRelease {
    pub fn has_integrity_source(&self) -> bool {
        self.digest.as_deref().and_then(parse_digest_hex).is_some()
            || self.sha256_url.as_deref().map(|u| !u.is_empty()).unwrap_or(false)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct UpdateView {
    pub phase: UpdatePhase,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_bytes: Option<u64>,
    pub notes: String,
    pub can_install: bool,
    pub last_checked_at: Option<String>,
    pub error: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedState {
    #[serde(default)]
    last_check_epoch: i64,
    #[serde(default)]
    found: Option<FoundRelease>,
}

struct Inner {
    state_dir: PathBuf,
    current_version: String,
    phase: UpdatePhase,
    last_check_epoch: i64,
    found: Option<FoundRelease>,
    error: Option<String>,
    downloaded_bytes: u64,
    total_bytes: u64,
}

pub struct Updater {
    inner: Arc<Mutex<Inner>>,
    auto_check: Arc<AtomicBool>,
}

impl Updater {
    pub fn new(id: &Identity, auto_check: bool) -> Self {
        let state_dir = id.state_dir();
        let current_version = env!("CARGO_PKG_VERSION").to_string();
        let mut persisted = load_state(&state_dir);

        // Если уже обновились до найденной версии (или новее) — забываем её и чистим кэш установщиков.
        let mut phase = UpdatePhase::Idle;
        if let Some(ref f) = persisted.found {
            if is_newer(&f.version, &current_version) && is_valid_found(f, &api_url()) {
                phase = UpdatePhase::Available;
            } else {
                persisted.found = None;
                save_state(&state_dir, &persisted);
                cleanup_update_dir(&state_dir, true);
            }
        } else {
            cleanup_update_dir(&state_dir, false);
        }

        // Проверяем, не оставил ли предыдущий запуск тихого установщика файл ошибки.
        let mut error = None;
        let err_file = state_dir.join("update").join("last-error.txt");
        if let Ok(text) = std::fs::read_to_string(&err_file) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                error = Some(trimmed.to_string());
                if phase == UpdatePhase::Idle {
                    phase = UpdatePhase::Error;
                }
            }
            let _ = std::fs::remove_file(&err_file);
        }

        let inner = Inner {
            state_dir,
            current_version,
            phase,
            last_check_epoch: persisted.last_check_epoch,
            found: persisted.found,
            error,
            downloaded_bytes: 0,
            total_bytes: 0,
        };
        Self {
            inner: Arc::new(Mutex::new(inner)),
            auto_check: Arc::new(AtomicBool::new(auto_check)),
        }
    }

    pub fn view(&self) -> UpdateView {
        let g = self.inner.lock().unwrap();
        build_view(&g)
    }

    pub fn available_version(&self) -> Option<String> {
        let g = self.inner.lock().unwrap();
        match g.phase {
            UpdatePhase::Available | UpdatePhase::Downloading | UpdatePhase::Verifying | UpdatePhase::Installing => {
                g.found.as_ref().map(|f| f.version.clone())
            }
            _ => None,
        }
    }

    pub fn set_auto_check(&self, app: &AppHandle, enabled: bool) {
        let prev = self.auto_check.swap(enabled, Ordering::SeqCst);
        if enabled && !prev {
            let need = {
                let g = self.inner.lock().unwrap();
                should_auto_check(&g, now_epoch())
            };
            if need {
                spawn_check(app.clone(), false);
            }
        }
    }
}

pub fn available_version(app: &AppHandle) -> Option<String> {
    app.try_state::<Updater>().and_then(|u| u.available_version())
}

pub fn set_auto_check(app: &AppHandle, enabled: bool) {
    if let Some(u) = app.try_state::<Updater>() {
        u.set_auto_check(app, enabled);
    }
}

/// Запустить фоновый ежедневный проверщик обновлений (не тормозит старт).
pub fn start_background(app: &AppHandle) {
    let handle = app.clone();
    std::thread::Builder::new()
        .name("pc-updater".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(INITIAL_DELAY_SECS));
            loop {
                let want = handle
                    .try_state::<Updater>()
                    .map(|u| {
                        u.auto_check.load(Ordering::SeqCst) && {
                            let g = u.inner.lock().unwrap();
                            should_auto_check(&g, now_epoch())
                        }
                    })
                    .unwrap_or(false);
                if want {
                    run_check(&handle, false);
                }
                std::thread::sleep(Duration::from_secs(TICK_INTERVAL_SECS));
            }
        })
        .ok();
}

fn should_auto_check(g: &Inner, now: i64) -> bool {
    if matches!(
        g.phase,
        UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Verifying | UpdatePhase::Installing
    ) {
        return false;
    }
    g.last_check_epoch <= 0 || now - g.last_check_epoch >= CHECK_INTERVAL_SECS
}

fn build_view(g: &Inner) -> UpdateView {
    let api = api_url();
    let can_install = g
        .found
        .as_ref()
        .map(|f| is_valid_found(f, &api) && f.has_integrity_source())
        .unwrap_or(false);
    let last_checked_at = (g.last_check_epoch > 0)
        .then(|| chrono::DateTime::from_timestamp(g.last_check_epoch, 0))
        .flatten()
        .map(|dt| dt.with_timezone(&chrono::Local).format("%d.%m %H:%M").to_string());
    UpdateView {
        phase: g.phase,
        current_version: g.current_version.clone(),
        latest_version: g.found.as_ref().map(|f| f.version.clone()),
        release_url: g
            .found
            .as_ref()
            .map(|f| f.release_url.clone())
            .unwrap_or_else(|| RELEASES_URL.to_string()),
        asset_name: g.found.as_ref().map(|f| f.asset_name.clone()),
        asset_bytes: g.found.as_ref().and_then(|f| (f.asset_bytes > 0).then_some(f.asset_bytes)),
        notes: g.found.as_ref().map(|f| f.notes.clone()).unwrap_or_default(),
        can_install,
        last_checked_at,
        error: g.error.clone(),
        downloaded_bytes: g.downloaded_bytes,
        total_bytes: g.total_bytes,
    }
}

fn emit_state(app: &AppHandle, view: &UpdateView) {
    let _ = app.emit("pc:update", view);
    crate::os::tray::refresh_appearance(app);
}

fn api_url() -> String {
    std::env::var("PC_UPDATE_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| API_URL.to_string())
}

fn now_epoch() -> i64 {
    chrono::Utc::now().timestamp()
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join("update-state.json")
}

fn load_state(dir: &Path) -> PersistedState {
    std::fs::read_to_string(state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(dir: &Path, st: &PersistedState) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(bytes) = serde_json::to_vec_pretty(st) {
        let _ = pc_core::store::repo::write_atomic(&state_path(dir), &bytes);
    }
}

fn cleanup_update_dir(state_dir: &Path, remove_all_setups: bool) {
    let dir = state_dir.join("update");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let cutoff = std::time::SystemTime::now().checked_sub(Duration::from_secs(24 * 3600));
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_tmp = name.ends_with(".part") || name.ends_with(".ps1");
        let is_setup = name.ends_with(".exe");
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .zip(cutoff)
            .map(|(m, c)| m < c)
            .unwrap_or(false);
        if is_tmp || (is_setup && (remove_all_setups || stale)) {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn spawn_check(app: AppHandle, manual: bool) {
    std::thread::Builder::new()
        .name("pc-update-check".into())
        .spawn(move || {
            run_check(&app, manual);
        })
        .ok();
}

fn run_check(app: &AppHandle, manual: bool) -> UpdateView {
    let Some(updater) = app.try_state::<Updater>() else {
        return UpdateView {
            phase: UpdatePhase::Error,
            current_version: env!("CARGO_PKG_VERSION").into(),
            latest_version: None,
            release_url: RELEASES_URL.into(),
            asset_name: None,
            asset_bytes: None,
            notes: String::new(),
            can_install: false,
            last_checked_at: None,
            error: Some("сервис обновлений не инициализирован".into()),
            downloaded_bytes: 0,
            total_bytes: 0,
        };
    };

    let (current_version, state_dir, prev_found) = {
        let mut g = updater.inner.lock().unwrap();
        if matches!(
            g.phase,
            UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Verifying | UpdatePhase::Installing
        ) {
            return build_view(&g);
        }
        g.phase = UpdatePhase::Checking;
        g.error = None;
        let view = build_view(&g);
        emit_state(app, &view);
        (g.current_version.clone(), g.state_dir.clone(), g.found.clone())
    };

    let url = api_url();
    let res = fetch_latest_release(&url, &current_version);
    let now = now_epoch();

    let view = {
        let mut g = updater.inner.lock().unwrap();
        match res {
            Ok(Some(found)) => {
                let is_fresh = prev_found.as_ref().map(|p| p.version != found.version).unwrap_or(true);
                g.found = Some(found.clone());
                g.phase = UpdatePhase::Available;
                g.error = None;
                g.last_check_epoch = now;
                save_state(&state_dir, &PersistedState { last_check_epoch: now, found: Some(found.clone()) });
                if is_fresh || manual {
                    tracing::info!(version = %found.version, bytes = found.asset_bytes, "update.available");
                }
            }
            Ok(None) => {
                g.found = None;
                g.phase = UpdatePhase::Latest;
                g.error = None;
                g.last_check_epoch = now;
                save_state(&state_dir, &PersistedState { last_check_epoch: now, found: None });
                tracing::debug!(current = %current_version, "update.latest");
            }
            Err(err) => {
                // Повторная попытка через 1 час (как в FastMD), уже найденный релиз не стираем.
                let retry_mark = now - CHECK_INTERVAL_SECS + RETRY_INTERVAL_SECS;
                g.last_check_epoch = retry_mark;
                g.error = if manual || g.found.is_none() { Some(err.clone()) } else { None };
                g.phase = if g.found.is_some() { UpdatePhase::Available } else { UpdatePhase::Error };
                save_state(
                    &state_dir,
                    &PersistedState { last_check_epoch: retry_mark, found: g.found.clone() },
                );
                tracing::warn!(manual, err = %err, "update.check_failed");
            }
        }
        build_view(&g)
    };
    emit_state(app, &view);
    view
}

// ─── Tauri-команды ───────────────────────────────────────────────────────────

#[tauri::command]
pub async fn update_status(app: AppHandle) -> Result<UpdateView, CommandError> {
    let updater = app
        .try_state::<Updater>()
        .ok_or_else(|| CommandError { code: "internal".into(), text: "сервис обновлений недоступен".into() })?;
    Ok(updater.view())
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<UpdateView, CommandError> {
    let handle = app.clone();
    tokio::task::spawn_blocking(move || run_check(&handle, true))
        .await
        .map_err(|e| CommandError { code: "internal".into(), text: e.to_string() })
}

#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), CommandError> {
    // 1. Защита от установки во время активного Игрового режима.
    if let Some((phase, _)) = game_mode::status(&app) {
        if phase != GamePhase::Off {
            return Err(CommandError {
                code: "busy".into(),
                text: "Сначала выключите Игровой режим, затем повторите установку обновления.".into(),
            });
        }
    }
    let id = profile::identity();
    if id.state_dir().join("game-mode-session.json").exists() {
        return Err(CommandError {
            code: "busy".into(),
            text: "Обнаружен незавершённый сеанс Игрового режима. Сначала восстановите его.".into(),
        });
    }

    let updater = app
        .try_state::<Updater>()
        .ok_or_else(|| CommandError { code: "internal".into(), text: "сервис обновлений недоступен".into() })?;

    let (found, state_dir) = {
        let mut g = updater.inner.lock().unwrap();
        if matches!(g.phase, UpdatePhase::Downloading | UpdatePhase::Verifying | UpdatePhase::Installing) {
            return Err(CommandError { code: "busy".into(), text: "Обновление уже устанавливается.".into() });
        }
        let Some(f) = g.found.clone() else {
            return Err(CommandError { code: "invalid".into(), text: "Нет доступного обновления для установки.".into() });
        };
        if !is_valid_found(&f, &api_url()) || !f.has_integrity_source() {
            return Err(CommandError {
                code: "invalid".into(),
                text: "У релиза отсутствует проверенный SHA-256 — скачайте установщик вручную со страницы GitHub.".into(),
            });
        }
        g.phase = UpdatePhase::Downloading;
        g.error = None;
        g.downloaded_bytes = 0;
        g.total_bytes = f.asset_bytes;
        let v = build_view(&g);
        emit_state(&app, &v);
        (f, g.state_dir.clone())
    };

    let handle = app.clone();
    std::thread::Builder::new()
        .name("pc-update-install".into())
        .spawn(move || {
            run_download_and_install(&handle, &state_dir, &found);
        })
        .map_err(|e| CommandError { code: "os".into(), text: e.to_string() })?;
    Ok(())
}

#[tauri::command]
pub async fn update_open_release(app: AppHandle) -> Result<(), CommandError> {
    let url = app
        .try_state::<Updater>()
        .map(|u| u.view().release_url)
        .unwrap_or_else(|| RELEASES_URL.to_string());
    let allowed = format!("https://github.com/{GITHUB_REPO}/");
    let safe_url = if url.starts_with(&allowed) { url } else { RELEASES_URL.to_string() };
    open_url_in_browser(&safe_url).map_err(|e| CommandError { code: "os".into(), text: e })
}

fn run_download_and_install(app: &AppHandle, state_dir: &Path, found: &FoundRelease) {
    let last_emit = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));
    let app_prog = app.clone();
    let emit_gate = last_emit.clone();

    let result = download_and_verify(state_dir, found, &api_url(), |done, total| {
        if let Some(u) = app_prog.try_state::<Updater>() {
            let mut gate = emit_gate.lock().unwrap();
            let now = Instant::now();
            if now.duration_since(*gate) >= Duration::from_millis(150) || (total > 0 && done >= total) {
                *gate = now;
                let view = {
                    let mut g = u.inner.lock().unwrap();
                    g.downloaded_bytes = done;
                    if total > 0 {
                        g.total_bytes = total;
                    }
                    build_view(&g)
                };
                emit_state(&app_prog, &view);
            }
        }
    });

    let setup_path = match result {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(err = %err, "update.download_failed");
            if let Some(u) = app.try_state::<Updater>() {
                let view = {
                    let mut g = u.inner.lock().unwrap();
                    g.phase = UpdatePhase::Error;
                    g.error = Some(err);
                    build_view(&g)
                };
                emit_state(app, &view);
            }
            return;
        }
    };

    if std::env::var("PC_UPDATE_DRY_RUN").as_deref() == Ok("1") {
        tracing::info!(path = %setup_path.display(), "update.dry_run_verified");
        if let Some(u) = app.try_state::<Updater>() {
            let view = {
                let mut g = u.inner.lock().unwrap();
                g.phase = UpdatePhase::Available;
                g.error = None;
                build_view(&g)
            };
            emit_state(app, &view);
        }
        return;
    }

    // В dev-профиле не перезаписываем установленный Release (правило разделения профилей).
    if profile::identity().is_dev() {
        let msg = format!(
            "В dev-профиле автоустановка отключена. Установщик проверен по SHA-256 и сохранён: {}",
            setup_path.display()
        );
        tracing::info!(path = %setup_path.display(), "update.dev_skip_install");
        if let Some(u) = app.try_state::<Updater>() {
            let view = {
                let mut g = u.inner.lock().unwrap();
                g.phase = UpdatePhase::Available;
                g.error = Some(msg);
                build_view(&g)
            };
            emit_state(app, &view);
        }
        return;
    }

    if let Some(u) = app.try_state::<Updater>() {
        let view = {
            let mut g = u.inner.lock().unwrap();
            g.phase = UpdatePhase::Installing;
            g.error = None;
            build_view(&g)
        };
        emit_state(app, &view);
    }

    let start_hidden = app
        .get_webview_window("main")
        .map(|w| !w.is_visible().unwrap_or(false))
        .unwrap_or(true);

    if let Err(err) = spawn_apply_helper(state_dir, &setup_path, start_hidden) {
        tracing::error!(err = %err, "update.helper_failed");
        if let Some(u) = app.try_state::<Updater>() {
            let view = {
                let mut g = u.inner.lock().unwrap();
                g.phase = UpdatePhase::Error;
                g.error = Some(err);
                build_view(&g)
            };
            emit_state(app, &view);
        }
        return;
    }

    tracing::info!(version = %found.version, "update.launching_installer_and_exiting");
    crate::app::quit(app);
}

fn spawn_apply_helper(state_dir: &Path, setup_path: &Path, start_hidden: bool) -> Result<(), String> {
    let update_dir = state_dir.join("update");
    std::fs::create_dir_all(&update_dir).map_err(|e| format!("не удалось создать каталог update: {e}"))?;
    let script_path = update_dir.join("apply-update.ps1");
    let err_path = update_dir.join("last-error.txt");

    let local_app = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"));
    let install_dir = local_app.join("Projects control");
    let install_exe = install_dir.join("projects-control.exe");
    let pid = std::process::id();

    let script = r#"param(
  [int]$ParentPid,
  [string]$SetupPath,
  [string]$InstallDir,
  [string]$InstallExe,
  [string]$ErrFile,
  [int]$StartHidden = 0
)
$ErrorActionPreference = 'Continue'
$BackupExe = "$InstallExe.bak-prev"
try {
  $p = Get-Process -Id $ParentPid -ErrorAction SilentlyContinue
  if ($p) { $p.WaitForExit(20000) | Out-Null }
  Start-Sleep -Milliseconds 600
  if (Test-Path -LiteralPath $InstallExe) {
    Copy-Item -LiteralPath $InstallExe -Destination $BackupExe -Force -ErrorAction SilentlyContinue
  }
  $proc = Start-Process -FilePath $SetupPath -ArgumentList '/S' -Wait -PassThru
  if (-not $proc -or $proc.ExitCode -ne 0) {
    $code = if ($proc) { $proc.ExitCode } else { -1 }
    if ((-not (Test-Path -LiteralPath $InstallExe)) -and (Test-Path -LiteralPath $BackupExe)) {
      Copy-Item -LiteralPath $BackupExe -Destination $InstallExe -Force -ErrorAction SilentlyContinue
    }
    [System.IO.File]::WriteAllText($ErrFile, "Установщик завершился с кодом $code", [System.Text.UTF8Encoding]::new($false))
  } else {
    Remove-Item -LiteralPath $ErrFile -Force -ErrorAction SilentlyContinue
    Get-ChildItem -LiteralPath $InstallDir -Filter 'projects-control.exe.bak-*' -ErrorAction SilentlyContinue |
      Remove-Item -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $SetupPath -Force -ErrorAction SilentlyContinue
  }
} catch {
  if ((-not (Test-Path -LiteralPath $InstallExe)) -and (Test-Path -LiteralPath $BackupExe)) {
    Copy-Item -LiteralPath $BackupExe -Destination $InstallExe -Force -ErrorAction SilentlyContinue
  }
  [System.IO.File]::WriteAllText($ErrFile, "Ошибка установки: $($_.Exception.Message)", [System.Text.UTF8Encoding]::new($false))
} finally {
  if (Test-Path -LiteralPath $InstallExe) {
    if ($StartHidden -eq 1) {
      Start-Process -FilePath $InstallExe -ArgumentList '--autostart' | Out-Null
    } else {
      Start-Process -FilePath $InstallExe | Out-Null
    }
  }
  Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
}
"#;

    // UTF-8 с BOM, чтобы Windows PowerShell 5.1 корректно читал кириллицу.
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(script.as_bytes());
    std::fs::write(&script_path, &bom).map_err(|e| format!("не удалось записать apply-update.ps1: {e}"))?;

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script_path)
        .args(["-ParentPid", &pid.to_string(), "-SetupPath"])
        .arg(setup_path)
        .arg("-InstallDir")
        .arg(&install_dir)
        .arg("-InstallExe")
        .arg(&install_exe)
        .arg("-ErrFile")
        .arg(&err_path)
        .args(["-StartHidden", if start_hidden { "1" } else { "0" }])
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
        .map_err(|e| format!("не удалось запустить помощник установки: {e}"))?;

    Ok(())
}

fn open_url_in_browser(url: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::PCWSTR;
    let op = crate::os::wide("open");
    let target = crate::os::wide(url);
    // SAFETY: нуль-терминированные UTF-16 буферы живут до завершения вызова.
    let res = unsafe { ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if (res.0 as isize) <= 32 {
        return Err("не удалось открыть браузер".into());
    }
    Ok(())
}

// ─── Разбор релизов, semver, проверка URL и SHA-256 ──────────────────────────

/// Полный разбор версии SemVer 2.0 `MAJOR.MINOR.PATCH[-prerelease][+build]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub pre: Option<String>,
}

impl SemVer {
    pub fn canonical(&self) -> String {
        match &self.pre {
            Some(p) => format!("{}.{}.{}-{p}", self.major, self.minor, self.patch),
            None => format!("{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let core = (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != std::cmp::Ordering::Equal {
            return core;
        }
        match (&self.pre, &other.pre) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Greater, // стабильный релиз новее pre-release
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(a), Some(b)) => {
                for (pa, pb) in a.split('.').zip(b.split('.')) {
                    let ord = match (pa.parse::<u64>(), pb.parse::<u64>()) {
                        (Ok(na), Ok(nb)) => na.cmp(&nb),
                        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                        (Err(_), Err(_)) => pa.cmp(pb),
                    };
                    if ord != std::cmp::Ordering::Equal {
                        return ord;
                    }
                }
                a.split('.').count().cmp(&b.split('.').count())
            }
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub fn parse_semver_full(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim();
    let s = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed);
    if s.is_empty() {
        return None;
    }
    let without_build = s.split('+').next().unwrap_or(s);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => {
            if p.is_empty() || !p.split('.').all(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
                return None;
            }
            (c, Some(p.to_string()))
        }
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer { major, minor, patch, pre })
}

/// Разбор строгой стабильной версии `MAJOR.MINOR.PATCH` (без pre-release суффиксов).
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let v = parse_semver_full(raw)?;
    if v.pre.is_some() || raw.contains('+') {
        return None;
    }
    Some((v.major, v.minor, v.patch))
}

fn allow_prerelease() -> bool {
    std::env::var("PC_UPDATE_PRERELEASE").as_deref() == Ok("1")
}

/// Сравнение версий: pre-release кандидаты принимаются только при `allow_pre == true`,
/// при этом стабильный релиз (`1.0.0`) всегда считается новее pre-release текущей сборки (`1.0.0-rc.1`).
pub fn is_newer_with_pre(candidate: &str, current: &str, allow_pre: bool) -> bool {
    match (parse_semver_full(candidate), parse_semver_full(current)) {
        (Some(cand), Some(curr)) => {
            if cand.pre.is_some() && !allow_pre {
                return false;
            }
            cand > curr
        }
        _ => false,
    }
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    is_newer_with_pre(candidate, current, allow_prerelease())
}

fn parse_digest_hex(s: &str) -> Option<String> {
    let hex = s.trim().strip_prefix("sha256:")?;
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn parse_sha256_file(text: &str) -> Option<String> {
    let first = text.trim_start();
    if first.len() < 64 {
        return None;
    }
    let candidate = &first[..64];
    if candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(candidate.to_ascii_lowercase())
    } else {
        None
    }
}

fn loopback_origin(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let host_port = rest.split('/').next()?;
    let host = host_port.split(':').next()?;
    if host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") {
        Some(format!("http://{host_port}/"))
    } else {
        None
    }
}

pub fn is_allowed_download_url(download_url: &str, tag: &str, api_endpoint: &str) -> bool {
    if let Some(origin) = loopback_origin(api_endpoint) {
        return download_url.starts_with(&origin);
    }
    let prefix = format!("https://github.com/{GITHUB_REPO}/releases/download/{tag}/");
    download_url.starts_with(&prefix)
}

fn is_valid_found(f: &FoundRelease, api_endpoint: &str) -> bool {
    if parse_semver_full(&f.version).is_none() || f.tag.is_empty() || f.asset_name.is_empty() {
        return false;
    }
    if !is_allowed_download_url(&f.download_url, &f.tag, api_endpoint) {
        return false;
    }
    if let Some(ref sha_url) = f.sha256_url {
        if !is_allowed_download_url(sha_url, &f.tag, api_endpoint) {
            return false;
        }
    }
    true
}

/// Убрать разметку Markdown и служебный хвост про установку/хеши (как в DotaHelper).
pub fn clean_release_notes(raw: &str) -> String {
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        let low = t.to_ascii_lowercase();
        if t.starts_with("##")
            && (low.contains("установ")
                || low.contains("install")
                || low.contains("sha256")
                || low.contains("sha-256")
                || low.contains("checksum"))
        {
            break;
        }
        if t.is_empty() {
            if !out.is_empty() && !out.last().map(|s: &String| s.is_empty()).unwrap_or(false) {
                out.push(String::new());
            }
            continue;
        }
        let cleaned = t
            .trim_start_matches('#')
            .trim()
            .replace("**", "")
            .replace('`', "");
        if !cleaned.is_empty() {
            out.push(cleaned);
        }
    }
    while out.last().map(|s| s.is_empty()).unwrap_or(false) {
        out.pop();
    }
    let joined = out.join("\n");
    let mut chars = joined.chars();
    let clipped: String = chars.by_ref().take(1000).collect();
    if chars.next().is_some() {
        format!("{clipped}…")
    } else {
        clipped
    }
}

#[derive(Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn is_setup_exe(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".exe") && low.contains("setup")
}

fn parse_release_json(body: &[u8], current_version: &str, api_endpoint: &str) -> Result<Option<FoundRelease>, String> {
    let rel: GhRelease = serde_json::from_slice(body).map_err(|e| format!("Ошибка разбора ответа GitHub: {e}"))?;
    let allow_pre = allow_prerelease();
    if rel.draft || (rel.prerelease && !allow_pre) {
        return Ok(None);
    }
    let tag = rel.tag_name.trim().to_string();
    let Some(parsed) = parse_semver_full(&tag) else {
        return Ok(None);
    };
    let version = parsed.canonical();
    if !is_newer_with_pre(&version, current_version, allow_pre) {
        return Ok(None);
    }

    let setup = rel
        .assets
        .iter()
        .find(|a| is_setup_exe(&a.name) && is_allowed_download_url(&a.browser_download_url, &tag, api_endpoint));
    let Some(asset) = setup else {
        return Ok(None);
    };

    let exact_sha_name = format!("{}.sha256", asset.name);
    let sha_asset = rel
        .assets
        .iter()
        .find(|a| {
            (a.name.eq_ignore_ascii_case(&exact_sha_name)
                || (a.name.to_ascii_lowercase().contains("setup") && a.name.to_ascii_lowercase().ends_with(".sha256")))
                && is_allowed_download_url(&a.browser_download_url, &tag, api_endpoint)
        });

    let release_url = if rel.html_url.starts_with(&format!("https://github.com/{GITHUB_REPO}/")) {
        rel.html_url
    } else {
        RELEASES_URL.to_string()
    };

    Ok(Some(FoundRelease {
        version,
        tag,
        release_url,
        download_url: asset.browser_download_url.clone(),
        sha256_url: sha_asset.map(|a| a.browser_download_url.clone()),
        digest: asset.digest.as_deref().and_then(parse_digest_hex).map(|h| format!("sha256:{h}")),
        asset_name: asset.name.clone(),
        asset_bytes: asset.size,
        notes: clean_release_notes(rel.body.as_deref().unwrap_or("")),
    }))
}

fn fetch_latest_release(api_endpoint: &str, current_version: &str) -> Result<Option<FoundRelease>, String> {
    let mut body = Vec::new();
    let (status, _) = winhttp_get(
        api_endpoint,
        Some("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"),
        12_000,
        MAX_API_BYTES as u64,
        |chunk, _done, _total| {
            body.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    if status == 404 {
        return Err("Релизы на GitHub ещё не опубликованы.".into());
    }
    if status == 403 || status == 429 {
        return Err("Превышен лимит запросов GitHub API — попробуйте позже.".into());
    }
    if status != 200 {
        return Err(format!("GitHub вернул HTTP {status}"));
    }
    parse_release_json(&body, current_version, api_endpoint)
}

fn download_and_verify(
    state_dir: &Path,
    found: &FoundRelease,
    api_endpoint: &str,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    if !is_valid_found(found, api_endpoint) {
        return Err("Некорректный адрес установочного файла релиза.".into());
    }

    // 1. Собираем ожидаемые SHA-256 (digest из API и/или файл .sha256).
    let mut expected_hashes: Vec<String> = Vec::new();
    if let Some(d) = found.digest.as_deref().and_then(parse_digest_hex) {
        expected_hashes.push(d);
    }
    if let Some(ref sha_url) = found.sha256_url {
        let mut sha_bytes = Vec::new();
        let (status, _) = winhttp_get(sha_url, None, 15_000, MAX_SHA_BYTES as u64, |chunk, _, _| {
            sha_bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        if status != 200 {
            return Err(format!("Не удалось скачать контрольную сумму SHA-256 (HTTP {status})."));
        }
        let text = String::from_utf8_lossy(&sha_bytes);
        let parsed = parse_sha256_file(&text)
            .ok_or_else(|| "Файл .sha256 имеет неверный формат.".to_string())?;
        if let Some(first) = expected_hashes.first() {
            if first != &parsed {
                return Err("Несовпадение SHA-256 между GitHub API и файлом .sha256.".into());
            }
        } else {
            expected_hashes.push(parsed);
        }
    }
    let expected_sha = expected_hashes
        .first()
        .cloned()
        .ok_or_else(|| "У релиза отсутствует контрольная сумма SHA-256.".to_string())?;

    // 2. Потоковая загрузка во временный файл .part + расчёт SHA-256 на лету.
    let update_dir = state_dir.join("update");
    std::fs::create_dir_all(&update_dir).map_err(|e| format!("Не удалось создать каталог update: {e}"))?;
    let safe_ver: String = found
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    let final_path = update_dir.join(format!("ProjectsControl-Setup-{safe_ver}.exe"));
    let part_path = update_dir.join(format!("ProjectsControl-Setup-{safe_ver}.exe.part"));
    let _ = std::fs::remove_file(&part_path);

    let mut file = std::fs::File::create(&part_path)
        .map_err(|e| format!("Не удалось создать временный файл установщика: {e}"))?;
    let mut hasher = Sha256::new();
    let mut written: u64 = 0;

    let dl = winhttp_get(
        &found.download_url,
        None,
        180_000,
        MAX_INSTALLER_BYTES,
        |chunk, done, total| {
            file.write_all(chunk).map_err(|e| format!("Ошибка записи установщика: {e}"))?;
            hasher.update(chunk);
            written += chunk.len() as u64;
            on_progress(done, if total > 0 { total } else { found.asset_bytes });
            Ok(())
        },
    );

    let status = match dl {
        Ok((s, _)) => s,
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err(e);
        }
    };
    let _ = file.sync_all();
    drop(file);

    if status != 200 {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("Не удалось скачать установщик (HTTP {status})."));
    }

    let min_bytes = if loopback_origin(api_endpoint).is_some() { 16 } else { MIN_INSTALLER_BYTES };
    if written < min_bytes {
        let _ = std::fs::remove_file(&part_path);
        return Err("Скачанный файл слишком мал — установка отменена.".into());
    }
    if found.asset_bytes > 0 && written != found.asset_bytes {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!(
            "Размер файла ({written} Б) не совпадает с указанным в релизе ({} Б).",
            found.asset_bytes
        ));
    }

    let actual_sha = hex_lower(&hasher.finalize());
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(&part_path);
        return Err("Контрольная сумма SHA-256 не совпала — файл удалён.".into());
    }

    let _ = std::fs::remove_file(&final_path);
    std::fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Не удалось сохранить проверенный установщик: {e}"))?;
    Ok(final_path)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

// ─── Нативный WinHTTP-клиент (Schannel TLS + системный авто-прокси) ──────────

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: дескриптор получен из WinHttp* и закрывается ровно один раз.
            unsafe {
                let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn winhttp_get(
    url: &str,
    extra_headers: Option<&str>,
    timeout_ms: i32,
    max_bytes: u64,
    mut on_chunk: impl FnMut(&[u8], u64, u64) -> Result<(), String>,
) -> Result<(u32, u64), String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows_core::{PCWSTR, PWSTR};

    let url_w: Vec<u16> = url.encode_utf16().collect();
    let mut host_buf = vec![0u16; 256];
    let mut path_buf = vec![0u16; 4096];
    let mut uc = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: PWSTR(host_buf.as_mut_ptr()),
        dwHostNameLength: (host_buf.len() - 1) as u32,
        lpszUrlPath: PWSTR(path_buf.as_mut_ptr()),
        dwUrlPathLength: (path_buf.len() - 1) as u32,
        ..Default::default()
    };

    // SAFETY: валидные буферы с местом под нуль-терминатор.
    unsafe { WinHttpCrackUrl(&url_w, 0, &mut uc) }.map_err(|e| format!("Некорректный URL: {e}"))?;
    let host_len = uc.dwHostNameLength as usize;
    let path_len = uc.dwUrlPathLength as usize;
    host_buf[host_len] = 0;
    path_buf[path_len] = 0;
    let is_https = uc.nScheme == WINHTTP_INTERNET_SCHEME(2); // INTERNET_SCHEME_HTTPS

    let ua = crate::os::wide(&format!("ProjectsControl/{}", env!("CARGO_PKG_VERSION")));
    // SAFETY: корректные нуль-терминированные строки; закрывается через WinHttpHandle.
    let session = unsafe {
        WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen не удалось инициализировать".into());
    }
    let session = WinHttpHandle(session);
    // SAFETY: валидный session handle.
    let _ = unsafe { WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms) };

    // SAFETY: валидный session handle и нуль-терминированный host_buf.
    let conn = unsafe { WinHttpConnect(session.0, PCWSTR(host_buf.as_ptr()), uc.nPort, 0) };
    if conn.is_null() {
        return Err("Не удалось подключиться к серверу обновлений".into());
    }
    let conn = WinHttpHandle(conn);

    let verb = crate::os::wide("GET");
    let flags = if is_https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    // SAFETY: валидный conn handle и нуль-терминированные строки.
    let req = unsafe {
        WinHttpOpenRequest(
            conn.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path_buf.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        )
    };
    if req.is_null() {
        return Err("Не удалось открыть HTTP-запрос".into());
    }
    let req = WinHttpHandle(req);

    // Запрет понижения HTTPS -> HTTP при редиректах (как в DotaHelper).
    let redir = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
    // SAFETY: валидный req handle и 4-байтовый DWORD.
    unsafe { WinHttpSetOption(Some(req.0 as *const c_void), WINHTTP_OPTION_REDIRECT_POLICY, Some(&redir)) }
        .map_err(|e| format!("Не удалось задать политику редиректов: {e}"))?;

    let hdrs_w: Option<Vec<u16>> = extra_headers.map(|h| h.encode_utf16().collect());
    // SAFETY: валидный req handle и буфер заголовков.
    unsafe { WinHttpSendRequest(req.0, hdrs_w.as_deref(), None, 0, 0, 0) }
        .map_err(|e| format!("Сетевая ошибка при запросе: {e}"))?;
    // SAFETY: валидный req handle после SendRequest.
    unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }
        .map_err(|e| format!("Нет ответа от сервера: {e}"))?;

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let mut idx: u32 = 0;
    // SAFETY: status — u32, status_len = 4.
    unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut status_len,
            &mut idx,
        )
    }
    .map_err(|e| format!("Не удалось прочитать код ответа HTTP: {e}"))?;

    let mut content_len: u64 = 0;
    let mut cl_len = std::mem::size_of::<u64>() as u32;
    let mut cl_idx: u32 = 0;
    // SAFETY: content_len — u64, cl_len = 8; заголовок опционален.
    let has_cl = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            PCWSTR::null(),
            Some(&mut content_len as *mut u64 as *mut c_void),
            &mut cl_len,
            &mut cl_idx,
        )
    }
    .is_ok();
    let total = if has_cl { content_len } else { 0 };
    if total > max_bytes {
        return Err(format!("Размер ответа ({total} Б) превышает лимит ({max_bytes} Б)."));
    }

    let mut received: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut avail: u32 = 0;
        // SAFETY: валидный req handle.
        unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) }
            .map_err(|e| format!("Ошибка чтения потока данных: {e}"))?;
        if avail == 0 {
            break;
        }
        let mut remaining = avail as usize;
        while remaining > 0 {
            let want = remaining.min(buf.len()) as u32;
            let mut got: u32 = 0;
            // SAFETY: buf имеет длину >= want.
            unsafe { WinHttpReadData(req.0, buf.as_mut_ptr() as *mut c_void, want, &mut got) }
                .map_err(|e| format!("Ошибка загрузки данных: {e}"))?;
            if got == 0 {
                break;
            }
            received += got as u64;
            if received > max_bytes {
                return Err(format!("Превышен максимальный размер загрузки ({max_bytes} Б)."));
            }
            on_chunk(&buf[..got as usize], received, total)?;
            remaining = remaining.saturating_sub(got as usize);
        }
    }
    Ok((status, received))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("0.2.1"), Some((0, 2, 1)));
        assert_eq!(parse_semver("v1.10.3"), Some((1, 10, 3)));
        assert_eq!(parse_semver("V2.0.0"), Some((2, 0, 0)));
        assert_eq!(parse_semver("0.3.0-beta.1"), None);
        assert_eq!(parse_semver("not-a-version"), None);

        assert!(is_newer("0.2.1", "0.2.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
        assert!(!is_newer_with_pre("0.3.0-rc1", "0.2.0", false));

        // Pre-release политика: RC-сборка обновляется до стабильной 1.0.0 без флага,
        // а pre-release кандидаты принимаются только при allow_pre == true.
        assert!(is_newer_with_pre("1.0.0", "1.0.0-rc.1", false));
        assert!(!is_newer_with_pre("1.0.0-rc.2", "1.0.0-rc.1", false));
        assert!(is_newer_with_pre("1.0.0-rc.2", "1.0.0-rc.1", true));
        assert!(is_newer_with_pre("1.0.0-rc.10", "1.0.0-rc.2", true));
        assert!(!is_newer_with_pre("1.0.0-rc.1", "1.0.0", true));
    }

    #[test]
    fn url_allowlist_is_strict() {
        let gh = API_URL;
        assert!(is_allowed_download_url(
            "https://github.com/beanbo/projects-control/releases/download/v0.2.1/ProjectsControl-Setup-0.2.1-x64.exe",
            "v0.2.1",
            gh
        ));
        assert!(!is_allowed_download_url(
            "https://evil.example.com/ProjectsControl-Setup-0.2.1-x64.exe",
            "v0.2.1",
            gh
        ));
        assert!(!is_allowed_download_url(
            "https://github.com/other/repo/releases/download/v0.2.1/setup.exe",
            "v0.2.1",
            gh
        ));
        assert!(is_allowed_download_url(
            "http://127.0.0.1:41234/files/setup.exe",
            "v0.2.1",
            "http://127.0.0.1:41234/latest"
        ));
    }

    #[test]
    fn parse_sha256_and_release_notes() {
        let h = "a".repeat(64);
        assert_eq!(parse_sha256_file(&format!("{h}  ProjectsControl-Setup.exe\n")), Some(h.clone()));
        assert_eq!(parse_digest_hex(&format!("sha256:{h}")), Some(h));
        assert_eq!(parse_digest_hex("md5:1234"), None);

        let notes = clean_release_notes(
            "## Что нового\n- **Автообновление** через `GitHub Releases`\n\n## Установка и SHA-256\n- checksums here",
        );
        assert!(notes.contains("Автообновление через GitHub Releases"));
        assert!(!notes.contains("checksums here"));
    }

    #[test]
    fn loopback_winhttp_check_download_and_sha256_verify() {
        let payload = b"MZ-mock-projects-control-installer-payload-0123456789";
        let sha_hex = hex_lower(&Sha256::digest(payload));

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let release_json = serde_json::json!({
            "tag_name": "v9.9.9",
            "html_url": format!("https://github.com/{GITHUB_REPO}/releases/tag/v9.9.9"),
            "body": "## Что нового\n- Тестовый релиз\n## SHA-256\nскрыть",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "ProjectsControl-Setup-9.9.9-x64.exe",
                    "browser_download_url": format!("{base}/ProjectsControl-Setup-9.9.9-x64.exe"),
                    "size": payload.len(),
                    "digest": format!("sha256:{sha_hex}")
                },
                {
                    "name": "ProjectsControl-Setup-9.9.9-x64.exe.sha256",
                    "browser_download_url": format!("{base}/ProjectsControl-Setup-9.9.9-x64.exe.sha256"),
                    "size": 100
                }
            ]
        })
        .to_string();
        let sha_body = format!("{sha_hex}  ProjectsControl-Setup-9.9.9-x64.exe\n");
        let bad_payload = b"MZ-TAMPERED-INSTALLER-BYTES-0123456789012345678901234";

        let srv = std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut sock, _)) = listener.accept() else { break };
                let mut req_buf = [0u8; 2048];
                let n = sock.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                let (ct, body): (&str, &[u8]) = match path {
                    "/latest" => ("application/json", release_json.as_bytes()),
                    "/ProjectsControl-Setup-9.9.9-x64.exe" => ("application/octet-stream", payload),
                    "/ProjectsControl-Setup-9.9.9-x64.exe.sha256" => ("text/plain", sha_body.as_bytes()),
                    "/tampered.exe" => ("application/octet-stream", bad_payload),
                    _ => ("text/plain", b"not found"),
                };
                let status = if ct == "text/plain" && body == b"not found" { "404 Not Found" } else { "200 OK" };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes());
                let _ = sock.write_all(body);
            }
        });

        let api = format!("{base}/latest");
        let found = fetch_latest_release(&api, "0.2.0").expect("fetch ok").expect("newer found");
        assert_eq!(found.version, "9.9.9");
        assert!(found.has_integrity_source());
        assert!(found.notes.contains("Тестовый релиз"));
        assert!(!found.notes.contains("скрыть"));

        let tmp = tempfile::tempdir().unwrap();
        let saved = download_and_verify(tmp.path(), &found, &api, |_, _| {}).expect("verified download");
        assert_eq!(std::fs::read(&saved).unwrap(), payload);

        // Подмена бинарника должна отсекаться по SHA-256 и не оставлять файл.
        let mut tampered = found.clone();
        tampered.download_url = format!("{base}/tampered.exe");
        tampered.asset_bytes = bad_payload.len() as u64;
        tampered.sha256_url = None;
        let err = download_and_verify(tmp.path(), &tampered, &api, |_, _| {}).unwrap_err();
        assert!(err.contains("SHA-256"), "expected sha256 error, got: {err}");

        let _ = srv.join();
    }
}
